//! A full Lace workbench: the Lace dock (geometry skin, edge tabs,
//! full-width edge bands and auto-hide sidebars) filled with LaceStyle widgets.
//!
//! ```sh
//! cargo run --release --features gpui-fast --example lace_workbench -- [theme]
//! ```
//!
//! Layout:
//!
//! - Left dock: Explorer (tree view), Search (form plus result list).
//! - Centre: Editor, Controls, Data (2000-row table), Layout (splitters and
//!   tab widgets), beside an Overview group (rings, tags, badges, stepper).
//! - Right dock: Properties (form), Appearance (live style tokens, palette).
//! - Bottom dock: Console (command line plus log), Problems (alerts).
//! - Top and bottom window drop targets open full-width, resizable bands.
//! - Sidebars: Navigation (right) and Mixer (bottom) start pinned.
//!
//! The top bar switches the theme and the dock preset, so every pane can be
//! checked against every theme while the panes are dragged, split, pinned and
//! resized.
//!
//! It also drives the layout and theme files:
//!
//! - **Save layout** writes the dock, full-width bands, pinned panels and
//!   floating panes to
//!   `%TEMP%/lace_workbench_layout.json`, plus one panel and one rail entry
//!   no host can provide - the "extension was uninstalled" case.
//! - **Load layout** reads it back: the dock through `DockArea::load`, the
//!   bands, rails and floating panes through their own states. The panel that
//!   cannot be built shows Lace's placeholder, keeps its saved entry, and is
//!   written back out by the next save.
//! - **Float Data** lifts a pane out of the dock, which is what the saved
//!   floating state records.
//! - **Theme JSON** loads `%TEMP%/lace_theme.json` (written on first press
//!   from the current preset) with per-role overrides on top, and repaints
//!   both gpui-kit and lace-widgets from the result.
//!
//! `cargo run --example lace_workbench -- --selfcheck` uses the real window
//! to check band geometry, drag and resize behavior, and layout round trips,
//! including panels no host can provide.
//!
//! With the `viz` feature (enabled by both backends) the centre dock also has
//! a **3D View** pane (a torus mesh, orbit/zoom, Fit, Wireframe; with the
//! `wgpu` feature a GPU button switches the offscreen presenter in and out,
//! with `shared-texture` also a GPU (zero-copy) choice that renders through a
//! D3D11/D3D12 shared texture, and the status line names the active transport)
//! and a **2D Graphs** pane
//! (4,096-bin spectrum and a 25 Hz streaming series on the reusable
//! `LinePlot`, plus contours, scatter and bar charts, a Grid toggle and SVG
//! export of the spectrum), and a **Charts** pane showing the ported `px`
//! builders (`line`, `scatter`, `bar`, `area`, `histogram`, `heatmap`).
//!
//! Restoring a dock rebuilds its panels through the `PanelRegistry`, so the
//! panes come back as new entities. Each builder calls
//! `lace_gpui::restore::track`, and after the load `Sidebars::adopt` and
//! `FloatingLayer::adopt` offer the rebuilt panes for pinning and floating
//! again. Pinned and floating panes save where they sat in the dock, so
//! unpinning or docking one after a restart puts it back in its group.

use gpui_kit::TaskExt as _;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::dock::{
    register_panel, DockArea, DockAreaState, PanelInfo, PanelState, PanelView as BasePanelView,
};
use gpui_kit::component::dock::{
    BasePanel, DockLayout, DockPlacement, Panel, PanelEvent, PanelHandle, PanelId,
};

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::theme::{ActiveTheme, Theme};
use gpui_kit::component::Icon;
use gpui_kit::*;
use gpui_kit::prelude::FluentBuilder as _;

use lace_gpui::dock_icons::tab_label;
use lace_gpui::edge_bands::{BandEdge, DockBandsState};
use lace_gpui::restore::DockSpot;
use lace_gpui::geometry::{
    DockGeometryStyle, GeometryDockSkin, OutlineStyle, SplitterCap, SplitterColors,
    SplitterLength, SplitterStyle,
};

/// The splitter handle shared by the Flagship and Minimal presets. `speed`
/// scales the stock 160 ms grow-in (1.10 = 10% faster).
fn flagship_splitter(s: SplitterStyle, speed: f32, cx: &App) -> SplitterStyle {
    let theme = cx.theme();
    s.thickness(px(3.))
        .grow(std::time::Duration::from_secs_f32(0.160 / speed))
        .length(SplitterLength::Percent(1.0))
        .cap(SplitterCap::Rounded)
        .colors(
            SplitterColors::default()
                .idle(theme.colors.background)
                .hovered(theme.colors.primary)
                .dragging(theme.colors.primary),
        )
}
use lace_gpui::floating::{FloatingLayer, FloatingPanesState};
use lace_gpui::overrides::ThemeOverrides;
use lace_gpui::sidebar::{SideEdge, SidebarEntry, SidebarFocus, Sidebars, SidebarsState};
use lace_gpui::skin;
use lace_widgets::controls as lw;
use lace_widgets::controls::{CheckState, Tone};
use lace_widgets::glyph::{self, Dir};
use lace_widgets::style::{hsla, rules, ActiveStyle, LaceStyle, State};
use lace_widgets::controls::DynamicRange;
use lace_widgets::views::{Column, Delegate, ItemModel, ItemView, Mode, SelectionMode, Value};

#[cfg(feature = "viz")]
use gpui_kit::component::chart::{BarChart, LineChart};
#[cfg(feature = "viz")]
use lace_viz::d3::scale::{LinearScale, LogScale, Scale};
#[cfg(feature = "viz")]
use lace_viz::mesh::{DataSet, Field};
#[cfg(feature = "viz")]
use lace_viz::scene3d::{Actor, Scene, TransferFunction};
#[cfg(feature = "viz")]
use lace_viz_gpui::px::{self as chart_px, BuildChart, ChartView};
#[cfg(feature = "viz")]
use lace_viz_gpui::{LinePlot, PlotStyle, SceneView};
#[cfg(feature = "wgpu")]
use lace_viz_gpui::WgpuPresenter;
#[cfg(feature = "wgpu")]
use lace_viz_gpui::CpuRaster;
#[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
use lace_viz_gpui::SharedTexturePresenter;

const THEMES: &[&lace_gpui::engine::ThemeSpec] = &lace_gpui::themes::ALL;

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// A Lucide icon from gpui-kit's bundled assets, by file name.
fn lucide(name: &str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

/// A widget callback that updates view `V` and repaints it.
fn on<V: 'static, T: 'static>(
    w: &WeakEntity<V>,
    f: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + 'static,
) -> impl Fn(T, &mut Window, &mut App) + 'static {
    let w = w.clone();
    move |v, window, cx| {
        let _ = w.update(cx, |this, cx| {
            f(this, v, window, cx);
            cx.notify();
        });
    }
}

/// A click callback that updates view `V` and repaints it.
fn tap<V: 'static>(
    w: &WeakEntity<V>,
    f: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let f = on(w, move |this, (), window, cx| f(this, window, cx));
    move |window, cx| f((), window, cx)
}

/// A pane's body: window colour, LaceStyle text, scrolls when tall with a
/// LaceStyle scrollbar that shows only while scrolling, over the content.
fn scroll_pane(id: &'static str, style: &LaceStyle) -> lw::ScrollArea {
    scroll_pane_bar(id, style, lw::ScrollbarVisibility::Scrolling)
}

/// A pane's body with a LaceStyle scrollbar on the right edge; `bar` sets
/// when it shows: `Always` (in its own lane), `Hover` or `Scrolling`
/// (automatic, over the content).
fn scroll_pane_bar(
    id: &'static str,
    style: &LaceStyle,
    bar: lw::ScrollbarVisibility,
) -> lw::ScrollArea {
    lw::ScrollArea::with(id, pane(style)).scrollbars(bar)
}

/// A pane's body that fills its panel without scrolling.
fn pane(style: &LaceStyle) -> Div {
    let pal = style.pal(State::NORMAL);
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(10.))
        // No fill of its own: the dock paints the theme's panel colour
        // behind every pane, as Lace's dock areas do.
        .text_color(hsla(pal.window_text))
        .text_size(px(style.font_size))
}

/// A framed view surface: base colour, frame line, frame radius.
fn framed(style: &LaceStyle) -> Div {
    let pal = style.pal(State::NORMAL);
    div()
        .bg(hsla(pal.base))
        .text_color(hsla(pal.text))
        .border_1()
        .border_color(hsla(rules::frame_line(style, State::NORMAL)))
        .rounded(px(style.frame_radius))
}

/// A group box at its natural height: `GroupBox` fills a stretched parent,
/// which in a scrolling column would share out the whole pane.
fn natural(group: lw::GroupBox) -> Div {
    div().flex_none().child(group)
}

fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}

/// A form row: a fixed label column and the control.
fn field(label: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().w(px(84.)).flex_none().child(label))
        .child(div().flex_1().min_w_0().child(control))
}

fn muted(style: &LaceStyle) -> Hsla {
    hsla(style.pal(State::NORMAL).placeholder)
}

fn input(window: &mut Window, cx: &mut App, text: &str) -> Entity<InputState> {
    let text = SharedString::from(text.to_string());
    cx.new(|cx| InputState::new(window, cx).default_value(text))
}

fn placeholder(window: &mut Window, cx: &mut App, text: &str) -> Entity<InputState> {
    let text = SharedString::from(text.to_string());
    cx.new(|cx| InputState::new(window, cx).placeholder(text))
}

/// The dock-panel boilerplate: focus, name and an icon-plus-label tab.
macro_rules! dock_panel {
    ($ty:ident, $title:literal, $icon:literal) => {
        impl EventEmitter<PanelEvent> for $ty {}

        impl Focusable for $ty {
            fn focus_handle(&self, _: &App) -> FocusHandle {
                self.focus.clone()
            }
        }

        impl BasePanel for $ty {
            // The sidebar rails label pinned panels by name.
            fn panel_name(&self) -> &'static str {
                $title
            }
        }

        impl Panel for $ty {
            fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div()
                    .text_color(cx.theme().colors.foreground)
                    .child(tab_label(Some(lucide($icon)), $title))
            }
        }

        impl $ty {
            const ICON: &'static str = $icon;
        }
    };
}

// ---------------------------------------------------------------------------
// Explorer: a project tree
// ---------------------------------------------------------------------------

struct Explorer {
    focus: FocusHandle,
    filter: Entity<InputState>,
    tree: Entity<ItemView>,
    hidden: bool,
}

dock_panel!(Explorer, "Explorer", "folder");

impl Explorer {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = cx.new(|_| {
            let mut m = ItemModel::new(["Name", "Size", "Kind"]);
            let tree: [(&str, &[&str]); 5] = [
                ("src", &["color.rs", "contrast.rs", "engine.rs", "geometry.rs", "sidebar.rs", "skin.rs"]),
                ("examples", &["dock_geometry.rs", "lace_workbench.rs", "widgets.rs"]),
                ("lace-widgets", &["controls", "style", "views", "glyph.rs"]),
                ("docs", &["README.md", "feasibility.md"]),
                ("assets", &["icons", "fonts"]),
            ];
            for (fi, (folder, files)) in tree.into_iter().enumerate() {
                let f = m.add_row(None, vec![folder.into(), Value::Empty, "folder".into()]);
                for (i, file) in files.iter().enumerate() {
                    let size = ((fi * 7 + i * 13) % 40 + 1) as i64;
                    let kind = if file.contains('.') { "file" } else { "folder" };
                    let r = m.add_row(Some(f), vec![(*file).into(), Value::Int(size), kind.into()]);
                    if kind == "folder" {
                        for k in 0..3 {
                            m.add_row(Some(r), vec![format!("mod_{k}.rs").into(), Value::Int(k as i64 + 2), "file".into()]);
                        }
                    }
                }
                m.set_expanded(f, fi < 2);
            }
            m
        });
        let tree = cx.new(|cx| {
            ItemView::new(&model, Mode::Tree, cx)
                .column(0, Column::interactive(170.))
                .column(1, Column::interactive(48.))
                .column(2, Column::stretch())
                .selection_mode(SelectionMode::Extended)
                .sorting(true)
                .alternating(true)
                .with_selected(&[2], cx)
        });
        Self {
            focus: cx.focus_handle(),
            filter: placeholder(window, cx, "Filter files"),
            tree,
            hidden: false,
        }
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        pane(&style)
            .child(
                row()
                    .gap(px(4.))
                    .child(lw::ToolButton::new("ex-new", "New").auto_raise())
                    .child(lw::ToolButton::new("ex-folder", "Folder").auto_raise())
                    .child(lw::ToolButton::new("ex-refresh", "Refresh").auto_raise())
                    .child(div().flex_1())
                    .child(
                        lw::ToolButton::new("ex-hidden", "Hidden")
                            .checked(self.hidden)
                            .on_click(tap(&w, |e: &mut Explorer, _, _| e.hidden = !e.hidden)),
                    ),
            )
            .child(lw::LineEdit::new("ex-filter", &self.filter))
            .child(div().flex_1().min_h_0().child(self.tree.clone()))
    }
}

// ---------------------------------------------------------------------------
// Search: a find form and a result list
// ---------------------------------------------------------------------------

struct Search {
    focus: FocusHandle,
    query: Entity<InputState>,
    replace: Entity<InputState>,
    options: [bool; 3],
    scope: usize,
    results: Entity<ItemView>,
}

dock_panel!(Search, "Search", "search");

impl Search {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hits = [
            "geometry.rs:412  splitter_bar",
            "geometry.rs:988  render_dock",
            "edge_tabs.rs:732  lace-edge-strip",
            "sidebar.rs:120  pin",
            "sidebar.rs:244  unpin",
            "skin.rs:405  tab_edges",
            "skin.rs:610  sidebar_style",
            "themes.rs:318  frame_radius",
        ];
        let model = cx.new(|_| ItemModel::list(hits));
        Self {
            focus: cx.focus_handle(),
            query: input(window, cx, "splitter"),
            replace: placeholder(window, cx, "Replace"),
            options: [false, true, false],
            scope: 0,
            results: cx.new(|cx| ItemView::new(&model, Mode::List, cx).alternating(true).with_selected(&[1], cx)),
        }
    }
}

impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let option = |i: usize, label: &'static str| {
            lw::CheckBox::new(SharedString::from(format!("se-opt{i}")))
                .label(label)
                .checked(self.options[i])
                .on_change(on(&w, move |s: &mut Search, v: CheckState, _, _| {
                    s.options[i] = v == CheckState::Checked
                }))
        };
        pane(&style)
            .child(lw::LineEdit::new("se-query", &self.query))
            .child(lw::LineEdit::new("se-replace", &self.replace))
            .child(
                row()
                    .gap(px(14.))
                    .child(option(0, "Case"))
                    .child(option(1, "Word"))
                    .child(option(2, "Regex")),
            )
            .child(
                row()
                    .child(
                        div().flex_1().child(
                            lw::ComboBox::new("se-scope", ["Workspace", "Open files", "Selection"])
                                .selected(Some(self.scope))
                                .on_select(on(&w, |s: &mut Search, i: usize, _, _| s.scope = i)),
                        ),
                    )
                    .child(lw::PushButton::new("se-find", "Find").default_button()),
            )
            .child(
                div()
                    .text_size(px(style.small_font_size))
                    .text_color(muted(&style))
                    .child("8 matches in 5 files"),
            )
            .child(div().flex_1().min_h_0().child(self.results.clone()))
    }
}

// ---------------------------------------------------------------------------
// Editor: a text edit under a formatting tool bar
// ---------------------------------------------------------------------------

struct Editor {
    focus: FocusHandle,
    text: Entity<TextareaState>,
    format: [bool; 3],
    font: usize,
    size: f64,
    wrap: bool,
}

dock_panel!(Editor, "Editor", "file-code");

impl Editor {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = "//! The Lace workbench.\n\
                    \n\
                    fn main() {\n    \
                        let tokens = lace_gpui::build(spec);\n    \
                        skin::apply(\"violet_haze\", cx);\n    \
                        lace_widgets::install_preset(\"violet_haze\", cx);\n\
                    }\n\
                    \n\
                    // Drag this tab into another group, split the centre,\n\
                    // or pin it to a sidebar from the title bar.\n";
        Self {
            focus: cx.focus_handle(),
            text: cx.new(|cx| TextareaState::new(window, cx).default_value(text)),
            format: [true, false, false],
            font: 0,
            size: 13.0,
            wrap: true,
        }
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let fmt = |i: usize, label: &'static str| {
            lw::ToolButton::new(SharedString::from(format!("ed-fmt{i}")), label)
                .auto_raise()
                .checked(self.format[i])
                .on_click(tap(&w, move |e: &mut Editor, _, _| e.format[i] = !e.format[i]))
        };
        pane(&style)
            .child(
                row()
                    .gap(px(4.))
                    .child(fmt(0, "B"))
                    .child(fmt(1, "I"))
                    .child(fmt(2, "U"))
                    .child(div().h(px(22.)).child(lw::toolbar_separator(&style, State::NORMAL, false)))
                    .child(
                        div().w(px(150.)).child(
                            lw::ComboBox::new("ed-font", ["Cascadia Mono", "Consolas", "Segoe UI"])
                                .selected(Some(self.font))
                                .on_select(on(&w, |e: &mut Editor, i: usize, _, _| e.font = i)),
                        ),
                    )
                    .child(
                        div().w(px(70.)).child(
                            lw::SpinBox::new("ed-size", self.size)
                                .range(8., 32.)
                                .on_change(on(&w, |e: &mut Editor, v: f64, _, _| e.size = v)),
                        ),
                    )
                    .child(div().flex_1())
                    .child(
                        lw::Switch::new("ed-wrap")
                            .label("Wrap")
                            .checked(self.wrap)
                            .on_change(on(&w, |e: &mut Editor, v: bool, _, _| e.wrap = v)),
                    ),
            )
            .child(div().flex_1().min_h_0().child(lw::TextEdit::new("ed-text", &self.text)))
            .child(
                row()
                    .text_size(px(style.small_font_size))
                    .child(lw::Breadcrumb::new("ed-crumbs", ["lace-gpui", "examples", "lace_workbench.rs"]))
                    .child(div().flex_1())
                    .child(lw::Tag::new("Rust").tone(Tone::Info))
                    .child(lw::Tag::new("UTF-8").tone(Tone::Neutral))
                    .child(lw::Tag::new("Saved").tone(Tone::Success)),
            )
    }
}

// ---------------------------------------------------------------------------
// Controls: every family of LaceStyle control in group boxes
// ---------------------------------------------------------------------------

struct Controls {
    focus: FocusHandle,
    toggle: bool,
    checks: [CheckState; 3],
    radio: usize,
    switch: bool,
    rating: usize,
    segment: usize,
    combo: usize,
    spins: [f64; 2],
    sliders: [f64; 2],
    dynamic: f64,
    line: Entity<InputState>,
    password: Entity<InputState>,
    editable: Entity<InputState>,
}

dock_panel!(Controls, "Controls", "sliders-horizontal");

impl Controls {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            toggle: true,
            checks: [CheckState::Unchecked, CheckState::Checked, CheckState::Partial],
            radio: 1,
            switch: true,
            rating: 3,
            segment: 1,
            combo: 0,
            spins: [42.0, 0.5],
            sliders: [40.0, 70.0],
            dynamic: 250.0,
            line: input(window, cx, "Line edit"),
            password: cx.new(|cx| InputState::new(window, cx).masked(true).default_value("secret")),
            editable: input(window, cx, "Editable"),
        }
    }
}

impl Render for Controls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();

        let buttons = lw::GroupBox::new("Buttons").child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    row()
                        .child(lw::PushButton::new("c-push", "Push"))
                        .child(lw::PushButton::new("c-default", "Default").default_button())
                        .child(lw::PushButton::new("c-flat", "Flat").flat())
                        .child(
                            lw::PushButton::new("c-toggle", "Toggle")
                                .checked(self.toggle)
                                .on_click(tap(&w, |c: &mut Controls, _, _| c.toggle = !c.toggle)),
                        )
                        .child(lw::PushButton::new("c-dis", "Disabled").disabled(true)),
                )
                .child(
                    row()
                        .child(lw::PushButton::new("c-danger", "Danger").tone(Tone::Danger))
                        .child(lw::PushButton::new("c-warning", "Warning").tone(Tone::Warning))
                        .child(lw::PushButton::new("c-success", "Success").tone(Tone::Success))
                        .child(lw::PushButton::new("c-info", "Info").tone(Tone::Info)),
                )
                .child(
                    row()
                        .child(lw::ToolButton::new("c-tool", "Tool"))
                        .child(lw::ToolButton::new("c-raise", "Raise").auto_raise())
                        .child(lw::ToolButton::new("c-split", "Split").split())
                        .child(
                            lw::Segmented::new("c-seg", ["Left", "Middle", "Right"])
                                .selected(Some(self.segment))
                                .on_select(on(&w, |c: &mut Controls, i: usize, _, _| c.segment = i)),
                        ),
                )
                .child(
                    lw::ButtonRow::new("c-row")
                        .button(lw::PushButton::new("c-apply", "Apply changes").icon(|c| glyph::check_mark(c).into_any_element()))
                        .button(lw::PushButton::new("c-remove", "Remove").icon(|c| glyph::dash(c).into_any_element()))
                        .button(lw::PushButton::new("c-expand", "Expand all").icon(|c| glyph::chevron(Dir::Down, c, 0.0).into_any_element()))
                        .button(lw::PushButton::new("c-close", "Close").icon(|c| glyph::cross(c, 8.0).into_any_element())),
                ),
        );

        let check = |i: usize, label: &'static str| {
            lw::CheckBox::new(SharedString::from(format!("c-chk{i}")))
                .label(label)
                .value(self.checks[i])
                .tristate(i == 2)
                .on_change(on(&w, move |c: &mut Controls, v: CheckState, _, _| c.checks[i] = v))
        };
        let radio = |i: usize, label: &'static str| {
            lw::RadioButton::new(SharedString::from(format!("c-rad{i}")))
                .label(label)
                .checked(self.radio == i)
                .on_select(tap(&w, move |c: &mut Controls, _, _| c.radio = i))
        };
        let toggles = lw::GroupBox::new("Checks, radios, switches").child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    row()
                        .gap(px(18.))
                        .child(check(0, "Check"))
                        .child(check(1, "Checked"))
                        .child(check(2, "Partial"))
                        .child(lw::CheckBox::new("c-chk-dis").label("Disabled").disabled(true)),
                )
                .child(
                    row()
                        .gap(px(18.))
                        .child(radio(0, "Radio"))
                        .child(radio(1, "Selected"))
                        .child(radio(2, "Third"))
                        .child(lw::RadioButton::new("c-rad-dis").label("Disabled").disabled(true)),
                )
                .child(
                    row()
                        .gap(px(18.))
                        .child(
                            lw::Switch::new("c-switch")
                                .label("Switch")
                                .checked(self.switch)
                                .on_change(on(&w, |c: &mut Controls, v: bool, _, _| c.switch = v)),
                        )
                        .child(lw::Switch::new("c-switch-dis").label("Disabled").disabled(true))
                        .child(
                            lw::Rating::new("c-rating", self.rating)
                                .on_change(on(&w, |c: &mut Controls, v: usize, _, _| c.rating = v)),
                        ),
                ),
        );

        let inputs = lw::GroupBox::new("Inputs").child(
            div()
                .grid()
                .grid_cols(2)
                .gap(px(8.))
                .child(lw::LineEdit::new("c-line", &self.line))
                .child(lw::LineEdit::new("c-password", &self.password))
                .child(
                    lw::ComboBox::new("c-combo", ["Combo", "Second", "Third"])
                        .selected(Some(self.combo))
                        .on_select(on(&w, |c: &mut Controls, i: usize, _, _| c.combo = i)),
                )
                .child(lw::ComboBox::new("c-combo-ed", ["Editable", "Other"]).editable(&self.editable))
                .child(
                    lw::SpinBox::new("c-spin0", self.spins[0])
                        .range(0., 100.)
                        .on_change(on(&w, |c: &mut Controls, v: f64, _, _| c.spins[0] = v)),
                )
                .child(
                    lw::SpinBox::new("c-spin1", self.spins[1])
                        .decimals(2)
                        .step(0.05)
                        .plus_minus()
                        .on_change(on(&w, |c: &mut Controls, v: f64, _, _| c.spins[1] = v)),
                ),
        );

        let pct = self.sliders[0];
        let ranges = lw::GroupBox::new("Range").child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(lw::Slider::new("c-sl0", self.sliders[0]).on_change(on(&w, |c: &mut Controls, v: f64, _, _| c.sliders[0] = v)))
                .child(
                    lw::Slider::new("c-sl1", self.sliders[1])
                        .ticks(lw::Ticks::Below, 10.0)
                        .on_change(on(&w, |c: &mut Controls, v: f64, _, _| c.sliders[1] = v)),
                )
                .child(lw::Slider::new("c-sl2", 30.0).disabled(true))
                .child(
                    lw::DynamicSlider::new("c-dyn", self.dynamic)
                        .range(DynamicRange::new().decimals(0))
                        .show_limits(true)
                        .on_change(on(&w, |c: &mut Controls, v: f64, _, _| c.dynamic = v)),
                )
                .child(lw::ProgressBar::new(pct))
                .child(lw::ProgressBar::new(0.0).busy())
                .child(
                    row()
                        .gap(px(14.))
                        .child(lw::ProgressRing::new(pct / 100.0))
                        .child(lw::ProgressRing::new(self.sliders[1] / 100.0).size(28.0).no_label())
                        .child(lw::Spinner::default())
                        .child(div().text_color(muted(&style)).child(format!("{}%", pct.round()))),
                ),
        );

        scroll_pane("controls-scroll", &style).child(
            div()
                .grid()
                .grid_cols(2)
                .gap(px(10.))
                .child(buttons)
                .child(toggles)
                .child(inputs)
                .child(ranges),
        )
    }
}

// ---------------------------------------------------------------------------
// Data: a 2000-row table with widget delegates
// ---------------------------------------------------------------------------

struct Data {
    focus: FocusHandle,
    filter: Entity<InputState>,
    table: Entity<ItemView>,
    alternating: bool,
    page: usize,
}

dock_panel!(Data, "Data", "table");

impl Data {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        const LEVELS: [&str; 3] = ["low", "medium", "high"];
        let rows = (0..2000).map(|i| {
            vec![
                Value::from(format!("Sample {i:04}")),
                Value::Int((i * 37 % 100) as i64),
                Value::from(LEVELS[i % 3]),
                Value::Bool(i % 4 == 0),
                Value::Int((i * 29 % 101) as i64),
                Value::Float(0.5 * (1 + i * 53 % 997) as f64),
                Value::Bool(i % 3 != 0),
                Value::Bool(i % 5 == 0),
                Value::Bool(i == 2),
                Value::Float((i * 13 % 101) as f64),
            ]
        });
        let model = cx.new(|_| {
            ItemModel::table(
                ["Name", "Qty", "Level", "Done", "Gain", "Scale (±50 %)", "Live", "Pin", "Primary", "Progress", "Action"],
                rows,
            )
        });
        let table = cx.new(|cx| {
            ItemView::new(&model, Mode::Table, cx)
                .column(0, Column::interactive(110.))
                .column(1, Column::interactive(64.).delegate(Delegate::number(0., 100., 1., 0)))
                .column(2, Column::interactive(90.).delegate(Delegate::choice(LEVELS)))
                .column(3, Column::fixed(48.).delegate(Delegate::Check))
                .column(4, Column::interactive(140.).delegate(Delegate::slider(0., 100., 1., 0)))
                .column(5, Column::interactive(170.).delegate(Delegate::dynamic_slider(DynamicRange::new().decimals(1))))
                .column(6, Column::fixed(56.).delegate(Delegate::Switch))
                .column(7, Column::fixed(64.).delegate(Delegate::toggle("Pin")))
                .column(8, Column::fixed(64.).delegate(Delegate::Radio))
                .column(9, Column::stretch().delegate(Delegate::Progress(100.)))
                .column(10, Column::fixed(76.).delegate(Delegate::button("Run", |_, _, _| {})))
                .selection_mode(SelectionMode::Extended)
                .sorting(true)
                .alternating(true)
                .with_selected(&[2], cx)
        });
        Self {
            focus: cx.focus_handle(),
            filter: placeholder(window, cx, "Filter rows"),
            table,
            alternating: true,
            page: 0,
        }
    }
}

impl Render for Data {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        pane(&style)
            .child(
                row()
                    .child(div().w(px(200.)).child(lw::LineEdit::new("da-filter", &self.filter)))
                    .child(
                        lw::CheckBox::new("da-alt")
                            .label("Alternating rows")
                            .checked(self.alternating)
                            .on_change(on(&w, |d: &mut Data, v: CheckState, _, cx| {
                                d.alternating = v == CheckState::Checked;
                                let on = d.alternating;
                                d.table.update(cx, |t, cx| t.set_alternating(on, cx));
                            })),
                    )
                    .child(div().flex_1())
                    .child(lw::PushButton::new("da-export", "Export"))
                    .child(lw::PushButton::new("da-run", "Run all").default_button()),
            )
            .child(div().flex_1().min_h_0().child(self.table.clone()))
            .child(
                row()
                    .child(lw::Pagination::new("da-pages", self.page, 20).on_select(on(&w, |d: &mut Data, p: usize, _, _| d.page = p)))
                    .child(div().flex_1())
                    .child(div().text_size(px(style.small_font_size)).text_color(muted(&style)).child("2000 rows")),
            )
    }
}

// ---------------------------------------------------------------------------
// Layout: splitters, restacking and tab widgets inside a dock panel
// ---------------------------------------------------------------------------

struct Layout {
    focus: FocusHandle,
    south: usize,
    west: usize,
    tool: usize,
}

dock_panel!(Layout, "Layout", "layout-dashboard");

impl Layout {
    fn new(cx: &mut Context<Self>) -> Self {
        Self { focus: cx.focus_handle(), south: 0, west: 1, tool: 0 }
    }
}

fn demo_pane(style: &LaceStyle, title: &'static str, note: &'static str) -> impl IntoElement {
    div().size_full().p(px(3.)).child(
        framed(style)
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .child(title)
            .child(div().text_size(px(style.small_font_size)).text_color(muted(style)).child(note)),
    )
}

impl Render for Layout {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let editor = lw::Splitter::new("ly-editor")
            .vertical()
            .restack(200.)
            .pane(demo_pane(&style, "Editor", "stacked >= 200 px tall"), 2.0)
            .pane(demo_pane(&style, "Console", ""), 1.0);
        let nested = lw::Splitter::new("ly-nested")
            .restack(380.)
            .pane(demo_pane(&style, "Sidebar", "side by side >= 380 px"), 1.0)
            .pane(editor, 2.5);
        let south = lw::TabWidget::new(
            lw::TabBar::new("ly-south", ["Output", "Debug"])
                .position(lw::TabPosition::South)
                .current(self.south)
                .on_select(on(&w, |l: &mut Layout, i: usize, _, _| l.south = i)),
            div().size_full().flex().items_center().justify_center().child(["Output tab", "Debug tab"][self.south]),
        );
        let west = lw::TabWidget::new(
            lw::TabBar::new("ly-west", ["One", "Two", "Three"])
                .position(lw::TabPosition::West)
                .current(self.west)
                .on_select(on(&w, |l: &mut Layout, i: usize, _, _| l.west = i)),
            div().size_full().flex().items_center().justify_center().child(format!("West tab {}", self.west + 1)),
        );
        let toolbox = lw::ToolBox::new("ly-toolbox")
            .page("General", div().child("Tool box pages fold like Qt's QToolBox."))
            .page("Advanced", div().child("Only one page is open at a time."))
            .page("About", div().child("LaceStyle chrome inside a Lace dock."))
            .current(self.tool)
            .on_select(on(&w, |l: &mut Layout, i: usize, _, _| l.tool = i));
        scroll_pane("layout-scroll", &style)
            .child(
                div()
                    .text_color(muted(&style))
                    .child("Content splitters live inside the dock: drag them, then narrow the panel to see them restack."),
            )
            .child(div().flex_none().h(px(280.)).child(lw::GroupBox::new("Nested restacking splitter").child(nested)))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap(px(10.))
                    .h(px(170.))
                    .child(div().flex_1().child(south))
                    .child(div().flex_1().child(west)),
            )
            .child(div().flex_none().h(px(200.)).child(toolbox))
    }
}

// ---------------------------------------------------------------------------
// Overview: status widgets
// ---------------------------------------------------------------------------

struct Overview {
    focus: FocusHandle,
    step: usize,
}

dock_panel!(Overview, "Overview", "gauge");

impl Overview {
    fn new(cx: &mut Context<Self>) -> Self {
        Self { focus: cx.focus_handle(), step: 1 }
    }
}

fn stat(style: &LaceStyle, label: &'static str, value: f64, tone: Tone) -> impl IntoElement {
    framed(style)
        .flex()
        .items_center()
        .gap(px(10.))
        .p(px(8.))
        .child(lw::ProgressRing::new(value).size(40.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(label)
                .child(lw::Tag::new(format!("{:.0}%", value * 100.0)).tone(tone).pill()),
        )
}

impl Render for Overview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        scroll_pane("overview-scroll", &style)
            .child(stat(&style, "Build", 0.92, Tone::Success))
            .child(stat(&style, "Coverage", 0.64, Tone::Warning))
            .child(stat(&style, "Contrast", 0.31, Tone::Danger))
            .child(lw::Separator::horizontal().label("Team"))
            .child(
                row()
                    .gap(px(14.))
                    .child(lw::Badge::count(7).on(lw::Avatar::new("Lace Style")))
                    .child(lw::Badge::dot().tone(Tone::Success).on(lw::Avatar::new("Gpui Kit").tone(Tone::Info)))
                    .child(lw::Badge::count(120).on(lw::Avatar::new("Weave").tone(Tone::Neutral))),
            )
            .child(
                row()
                    .child(lw::Tag::new("dock"))
                    .child(lw::Tag::new("widgets").tone(Tone::Info))
                    .child(lw::Tag::new("themes").tone(Tone::Neutral).outline())
                    .child(lw::Tag::new("v0.9.7").pill()),
            )
            .child(lw::Separator::horizontal().label("Release"))
            .child(
                lw::Stepper::new("ov-steps", ["Plan", "Build", "Test", "Ship"])
                    .current(self.step)
                    .on_select(on(&w, |o: &mut Overview, i: usize, _, _| o.step = i)),
            )
            .child(lw::Separator::horizontal().label("Loading"))
            .child(
                row()
                    .child(lw::Skeleton::circle(28.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(lw::Skeleton::block(150.0, 10.0))
                            .child(lw::Skeleton::block(100.0, 10.0)),
                    ),
            )
            .child(lw::Link::new("ov-link", "Open the release notes"))
    }
}

// ---------------------------------------------------------------------------
// Properties: a form
// ---------------------------------------------------------------------------

struct Properties {
    focus: FocusHandle,
    name: Entity<InputState>,
    width: f64,
    height: f64,
    opacity: f64,
    rotation: f64,
    visible: bool,
    locked: bool,
    blend: usize,
    align: usize,
}

dock_panel!(Properties, "Properties", "settings-2");

impl Properties {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            name: input(window, cx, "Layer 1"),
            width: 320.0,
            height: 180.0,
            opacity: 85.0,
            rotation: 30.0,
            visible: true,
            locked: false,
            blend: 0,
            align: 1,
        }
    }
}

impl Render for Properties {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        scroll_pane("props-scroll", &style)
            .child(natural(lw::GroupBox::new("Layer").child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(field("Name", lw::LineEdit::new("pr-name", &self.name)))
                    .child(field(
                        "Width",
                        lw::SpinBox::new("pr-w", self.width).range(0., 4096.).on_change(on(&w, |p: &mut Properties, v: f64, _, _| p.width = v)),
                    ))
                    .child(field(
                        "Height",
                        lw::SpinBox::new("pr-h", self.height).range(0., 4096.).on_change(on(&w, |p: &mut Properties, v: f64, _, _| p.height = v)),
                    ))
                    .child(field(
                        "Blend",
                        lw::ComboBox::new("pr-blend", ["Normal", "Multiply", "Screen", "Overlay"])
                            .selected(Some(self.blend))
                            .on_select(on(&w, |p: &mut Properties, i: usize, _, _| p.blend = i)),
                    ))
                    .child(field(
                        "Align",
                        lw::Segmented::new("pr-align", ["Left", "Centre", "Right"])
                            .selected(Some(self.align))
                            .on_select(on(&w, |p: &mut Properties, i: usize, _, _| p.align = i)),
                    )),
            )))
            .child(lw::CollapsibleGroupBox::new("pr-appearance", "Appearance").child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(field(
                        "Opacity",
                        lw::Slider::new("pr-opacity", self.opacity).on_change(on(&w, |p: &mut Properties, v: f64, _, _| p.opacity = v)),
                    ))
                    .child(field(
                        "Visible",
                        lw::Switch::new("pr-visible").checked(self.visible).on_change(on(&w, |p: &mut Properties, v: bool, _, _| p.visible = v)),
                    ))
                    .child(field(
                        "Locked",
                        lw::CheckBox::new("pr-locked")
                            .label("Prevent edits")
                            .checked(self.locked)
                            .on_change(on(&w, |p: &mut Properties, v: CheckState, _, _| p.locked = v == CheckState::Checked)),
                    )),
            ))
            .child(lw::CollapsibleGroupBox::new("pr-transform", "Transform").default_open(false).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(field(
                        "Rotation",
                        div().flex().items_center().gap(px(10.)).child(
                            lw::Dial::new("pr-rot", self.rotation)
                                .range(0., 360.)
                                .diameter(56.)
                                .notches(30.)
                                .on_change(on(&w, |p: &mut Properties, v: f64, _, _| p.rotation = v)),
                        )
                        .child(format!("{:.0}°", self.rotation)),
                    )),
            ))
            .child(
                row()
                    .child(div().flex_1())
                    .child(lw::PushButton::new("pr-reset", "Reset").flat())
                    .child(lw::PushButton::new("pr-apply", "Apply").default_button()),
            )
    }
}

// ---------------------------------------------------------------------------
// Appearance: live LaceStyle tokens and the palette
// ---------------------------------------------------------------------------

struct Appearance {
    focus: FocusHandle,
    skin: Rc<GeometryDockSkin>,
    close_buttons: bool,
}

dock_panel!(Appearance, "Appearance", "palette");

impl Appearance {
    fn new(skin: Rc<GeometryDockSkin>, cx: &mut Context<Self>) -> Self {
        Self { focus: cx.focus_handle(), skin, close_buttons: true }
    }
}

/// Reinstall the active style with one token changed; every widget repaints.
fn retoken(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut LaceStyle)) {
    let mut style = cx.global::<LaceStyle>().clone();
    f(&mut style);
    lace_widgets::style::install(style, cx);
    window.refresh();
}

/// Copy the app's pill settings onto the installed LaceStyle and reinstall it,
/// so lace-widgets tab bars follow the dock skin's pill state.
fn sync_pill_style(cx: &mut App) {
    let mut style = cx.global::<LaceStyle>().clone();
    style.pill_tabs = skin::pill_tabs(cx);
    style.pill_radius = skin::pill_radius(cx).map(f32::from);
    lace_widgets::style::install(style, cx);
}

fn apply_pill_tabs(enabled: bool, cx: &mut App) {
    skin::set_pill_tabs(enabled, cx);
    sync_pill_style(cx);
}

fn apply_pill_radius(radius: Option<Pixels>, cx: &mut App) {
    skin::set_pill_radius(radius, cx);
    sync_pill_style(cx);
}

impl Render for Appearance {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let pal = *style.pal(State::NORMAL);
        let pill_radius = skin::pill_radius(cx);
        let pill_default = f32::from(lace_gpui::edge_tabs::TabEdgeStyle::current(cx).radius);
        let swatches = [
            ("window", pal.window),
            ("text", pal.window_text),
            ("base", pal.base),
            ("base text", pal.text),
            ("button", pal.button),
            ("placeholder", pal.placeholder),
        ];
        scroll_pane("appearance-scroll", &style)
            .child(natural(lw::GroupBox::new("Style tokens").child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(field(
                        "Radius",
                        lw::SpinBox::new("ap-radius", style.frame_radius as f64)
                            .range(0., 16.)
                            .on_change(|v, window, cx| retoken(window, cx, |s| s.frame_radius = v as f32)),
                    ))
                    .child(field(
                        "Scrollbar",
                        lw::SpinBox::new("ap-bar", style.scrollbar_width as f64)
                            .range(4., 24.)
                            .on_change(|v, window, cx| {
                                retoken(window, cx, |s| {
                                    s.scrollbar_width = v as f32;
                                    s.scrollbar_rest = (v as f32 / 3.0).round().max(2.0);
                                })
                            }),
                    ))
                    .child(field(
                        "Tabs",
                        lw::CheckBox::new("ap-close")
                            .label("Close button on the active tab")
                            .checked(self.close_buttons)
                            .on_change(on(&w, |a: &mut Appearance, v: CheckState, _, cx| {
                                a.close_buttons = v == CheckState::Checked;
                                a.skin.set_close_button_visible(a.close_buttons, cx);
                            })),
                    ))
                    .child(field(
                        "Pill radius",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                lw::CheckBox::new("ap-pill-auto")
                                    .label("Theme default")
                                    .checked(pill_radius.is_none())
                                    .on_change(move |v: CheckState, _, cx| {
                                        let radius = if v == CheckState::Checked {
                                            None
                                        } else {
                                            Some(px(pill_default))
                                        };
                                        apply_pill_radius(radius, cx);
                                    }),
                            )
                            .when_some(pill_radius, |this, radius| {
                                this.child(
                                    div().w(px(72.)).child(
                                        lw::SpinBox::new("ap-pill-r", f64::from(radius))
                                            .range(0., 24.)
                                            .decimals(0)
                                            .on_change(|v, _, cx| {
                                                apply_pill_radius(Some(px(v as f32)), cx)
                                            }),
                                    ),
                                )
                            }),
                    )),
            )))
            .child(natural(lw::GroupBox::new(format!("Palette: {}", style.name)).child(
                div().grid().grid_cols(3).gap(px(8.)).children(swatches.into_iter().map(|(label, color)| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .h(px(28.))
                                .rounded(px(style.control_radius))
                                .border_1()
                                .border_color(hsla(rules::frame_line(&style, State::NORMAL)))
                                .bg(hsla(color)),
                        )
                        .child(div().text_size(px(style.small_font_size)).text_color(muted(&style)).child(label))
                })),
            )))
    }
}

// ---------------------------------------------------------------------------
// Navigation: tab widget, breadcrumb, pagination, stepper
// ---------------------------------------------------------------------------

struct Navigation {
    focus: FocusHandle,
    tab: usize,
    page: usize,
    step: usize,
}

dock_panel!(Navigation, "Navigation", "compass");

impl Navigation {
    fn new(cx: &mut Context<Self>) -> Self {
        Self { focus: cx.focus_handle(), tab: 0, page: 3, step: 2 }
    }
}

impl Render for Navigation {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let body = ["General settings", "Appearance settings", "Advanced settings"][self.tab];
        scroll_pane("nav-scroll", &style)
            .child(
                div().flex_none().h(px(120.)).child(lw::TabWidget::new(
                    lw::TabBar::new("nv-tabs", ["General", "Appearance", "Advanced"])
                        .current(self.tab)
                        .on_select(on(&w, |n: &mut Navigation, i: usize, _, _| n.tab = i)),
                    div().size_full().flex().items_center().justify_center().child(body),
                )),
            )
            .child(lw::Breadcrumb::new("nv-crumbs", ["Home", "Projects", "Lace", "Dock"]))
            .child(lw::Pagination::new("nv-pages", self.page, 9).on_select(on(&w, |n: &mut Navigation, p: usize, _, _| n.page = p)))
            .child(
                lw::Stepper::new("nv-steps", ["Seed", "Derive", "Enforce"])
                    .current(self.step)
                    .on_select(on(&w, |n: &mut Navigation, i: usize, _, _| n.step = i)),
            )
    }
}

// ---------------------------------------------------------------------------
// Console: a command line over a log
// ---------------------------------------------------------------------------

struct Console {
    focus: FocusHandle,
    command: Entity<InputState>,
    lines: Vec<(Tone, String)>,
    level: usize,
}

dock_panel!(Console, "Console", "square-terminal");

impl Console {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let lines = [
            (Tone::Info, "12:00:01  INFO   geometry skin installed"),
            (Tone::Neutral, "12:00:02  DEBUG  LaceStyle preset installed"),
            (Tone::Info, "12:00:03  INFO   13 panes in 6 groups, 2 pinned"),
            (Tone::Info, "12:00:04  INFO   v_split gaps painted as inset cards"),
            (Tone::Success, "12:00:05  OK     every pane rendered"),
        ];
        Self {
            focus: cx.focus_handle(),
            command: placeholder(window, cx, "Type a command and press Run"),
            lines: lines.into_iter().map(|(t, l)| (t, l.to_string())).collect(),
            level: 0,
        }
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.command.read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        self.lines.push((Tone::Neutral, format!("> {text}")));
        self.lines.push((Tone::Success, format!("ok: {} chars", text.len())));
        self.command.update(cx, |c, cx| c.set_value("", window, cx));
    }
}

impl Render for Console {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let level = self.level;
        let lines = self
            .lines
            .iter()
            .filter(|(tone, _)| level == 0 || (level == 1 && *tone == Tone::Warning) || (level == 2 && *tone == Tone::Info))
            .map(|(_, line)| div().child(line.clone()));
        pane(&style)
            .child(
                row()
                    .child(div().flex_1().min_w_0().child(lw::LineEdit::new("co-cmd", &self.command)))
                    .child(lw::PushButton::new("co-run", "Run").default_button().on_click(tap(&w, |c: &mut Console, window, cx| c.run(window, cx))))
                    .child(lw::PushButton::new("co-clear", "Clear").flat().on_click(tap(&w, |c: &mut Console, _, _| c.lines.clear())))
                    .child(
                        lw::Segmented::new("co-level", ["All", "Warn", "Info"])
                            .selected(Some(self.level))
                            .on_select(on(&w, |c: &mut Console, i: usize, _, _| c.level = i)),
                    ),
            )
            .child(
                framed(&style)
                    .id("co-log")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(6.))
                    .font_family("Cascadia Mono")
                    .text_size(px(12.))
                    .children(lines),
            )
    }
}

// ---------------------------------------------------------------------------
// Problems: alerts
// ---------------------------------------------------------------------------

struct Problems {
    focus: FocusHandle,
    filter: usize,
}

dock_panel!(Problems, "Problems", "triangle-alert");

impl Problems {
    fn new(cx: &mut Context<Self>) -> Self {
        Self { focus: cx.focus_handle(), filter: 0 }
    }
}

impl Render for Problems {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let all = [
            (Tone::Danger, "Errors", "contrast.rs: accent misses the 3:1 floor on light_neo."),
            (Tone::Warning, "Warnings", "geometry.rs: v_split gaps stay unapplied until the axis fix."),
            (Tone::Warning, "Warnings", "sidebar.rs: rail label clipped below 60 px."),
            (Tone::Info, "Info", "Two panes start pinned to sidebars."),
            (Tone::Success, "Info", "All 43 library tests pass."),
        ];
        let filter = ["All", "Errors", "Warnings", "Info"][self.filter];
        let alerts = all
            .into_iter()
            .filter(|(_, kind, _)| filter == "All" || *kind == filter)
            .map(|(tone, kind, text)| lw::Alert::new(tone, text).title(kind));
        scroll_pane("problems-scroll", &style)
            .child(
                row()
                    .child(
                        lw::Segmented::new("pb-filter", ["All", "Errors", "Warnings", "Info"])
                            .selected(Some(self.filter))
                            .on_select(on(&w, |p: &mut Problems, i: usize, _, _| p.filter = i)),
                    )
                    .child(lw::Badge::count(1).tone(Tone::Danger).on(div().px(px(4.)).child("errors")))
                    .child(lw::Badge::count(2).tone(Tone::Warning).on(div().px(px(4.)).child("warnings"))),
            )
            .children(alerts)
    }
}

// ---------------------------------------------------------------------------
// Mixer: vertical sliders and dials
// ---------------------------------------------------------------------------

struct Mixer {
    focus: FocusHandle,
    levels: [f64; 4],
    pans: [f64; 4],
    mutes: [bool; 4],
}

dock_panel!(Mixer, "Mixer", "audio-lines");

impl Mixer {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            levels: [70.0, 45.0, 85.0, 30.0],
            pans: [50.0, 20.0, 80.0, 50.0],
            mutes: [false, false, true, false],
        }
    }
}

impl Render for Mixer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let channels = ["Drums", "Bass", "Keys", "Vocal"].into_iter().enumerate().map(|(i, name)| {
            framed(&style)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .p(px(8.))
                .w(px(96.))
                .child(name)
                .child(
                    lw::Dial::new(SharedString::from(format!("mx-pan{i}")), self.pans[i])
                        .diameter(44.)
                        .notches(25.)
                        .on_change(on(&w, move |m: &mut Mixer, v: f64, _, _| m.pans[i] = v)),
                )
                .child(
                    div()
                        .h(px(130.))
                        .flex()
                        .gap(px(8.))
                        .child(
                            lw::Slider::new(SharedString::from(format!("mx-lvl{i}")), self.levels[i])
                                .vertical()
                                .disabled(self.mutes[i])
                                .on_change(on(&w, move |m: &mut Mixer, v: f64, _, _| m.levels[i] = v)),
                        )
                        .child(lw::ProgressBar::new(if self.mutes[i] { 0.0 } else { self.levels[i] }).vertical().thickness(6.0)),
                )
                .child(
                    lw::PushButton::new(SharedString::from(format!("mx-mute{i}")), "Mute")
                        .checked(self.mutes[i])
                        .on_click(tap(&w, move |m: &mut Mixer, _, _| m.mutes[i] = !m.mutes[i])),
                )
        });
        scroll_pane("mixer-scroll", &style).child(row().items_start().gap(px(10.)).children(channels))
    }
}

// ---------------------------------------------------------------------------
// 3D View: lace-viz-gpui's SceneView over a vendored triangle mesh
// ---------------------------------------------------------------------------

/// A torus as an unstructured triangle mesh with a point field: the shape
/// `lace-viz`'s surface preparation and CPU rasterizer consume.
#[cfg(feature = "viz")]
fn torus(major: usize, minor: usize) -> DataSet {
    let mut positions = Vec::with_capacity(major * minor);
    let mut heights = Vec::with_capacity(major * minor);
    for i in 0..major {
        let u = i as f64 / major as f64 * std::f64::consts::TAU;
        for j in 0..minor {
            let v = j as f64 / minor as f64 * std::f64::consts::TAU;
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let ring = 1.0 + 0.45 * cos_v;
            positions.push([ring * cos_u, ring * sin_u, 0.45 * sin_v]);
            heights.push(0.45 * sin_v);
        }
    }
    let mut triangles = Vec::with_capacity(major * minor * 2);
    for i in 0..major {
        let next_row = (i + 1) % major;
        for j in 0..minor {
            let next_col = (j + 1) % minor;
            let a = (i * minor + j) as u32;
            let b = (next_row * minor + j) as u32;
            let c = (i * minor + next_col) as u32;
            let d = (next_row * minor + next_col) as u32;
            // Wound counter-clockwise seen from outside, so the rasterizer's
            // smooth normals point away from the tube.
            triangles.push([a, b, d]);
            triangles.push([a, d, c]);
        }
    }
    DataSet::surface("torus", positions, &triangles).with_field(Field::scalar("height", heights))
}

/// Which presenter the 3D pane selected.
#[cfg(feature = "wgpu")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum View3dGpu {
    Cpu,
    Readback,
    #[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
    Shared,
}

/// The 3D pane: a `SceneView` with drag-to-orbit and wheel-to-zoom.
#[cfg(feature = "viz")]
struct View3d {
    focus: FocusHandle,
    view: Entity<SceneView>,
    wireframe: bool,
    /// Which GPU transport is selected (feature `wgpu`).
    #[cfg(feature = "wgpu")]
    gpu: View3dGpu,
    drag: Option<Point<Pixels>>,
    /// Last transport description printed, so the log follows presenter
    /// changes without repeating on every repaint.
    logged_transport: Option<String>,
}

#[cfg(feature = "viz")]
dock_panel!(View3d, "3D View", "box");

#[cfg(feature = "viz")]
impl View3d {
    fn new(cx: &mut Context<Self>) -> Self {
        let view = cx.new(|_| SceneView::fitted(Self::scene(false)));
        #[cfg(feature = "wgpu")]
        let gpu = {
            let shared = std::env::args().any(|arg| arg == "--view3d-shared");
            let readback = std::env::args().any(|arg| arg == "--view3d-gpu");
            #[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
            let initial = if shared {
                View3dGpu::Shared
            } else if readback {
                View3dGpu::Readback
            } else {
                View3dGpu::Cpu
            };
            #[cfg(not(all(windows, feature = "gpui-fast", feature = "shared-texture")))]
            let initial = if readback || shared {
                View3dGpu::Readback
            } else {
                View3dGpu::Cpu
            };
            match initial {
                View3dGpu::Cpu => {}
                View3dGpu::Readback => view.update(cx, |view, _| {
                    view.set_presenter(WgpuPresenter::new());
                }),
                #[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
                View3dGpu::Shared => view.update(cx, |view, _| {
                    view.set_presenter(SharedTexturePresenter::new());
                }),
            }
            initial
        };
        // The description only names the live transport after the first paint
        // has tried to open it; re-render once so the status line and log do.
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            view,
            wireframe: false,
            #[cfg(feature = "wgpu")]
            gpu,
            drag: None,
            logged_transport: None,
        }
    }

    /// Switches the view between the CPU rasterizer, the offscreen GPU
    /// presenter (which falls back to CPU when no adapter opens) and, with
    /// `shared-texture`, the zero-copy shared D3D11/D3D12 presenter (which
    /// falls back to the offscreen presenter, then CPU).
    #[cfg(feature = "wgpu")]
    fn set_gpu(&mut self, gpu: View3dGpu, cx: &mut Context<Self>) {
        self.gpu = gpu;
        self.view.update(cx, |view, cx| {
            match gpu {
                View3dGpu::Cpu => view.set_presenter(CpuRaster::new()),
                View3dGpu::Readback => view.set_presenter(WgpuPresenter::new()),
                #[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
                View3dGpu::Shared => view.set_presenter(SharedTexturePresenter::new()),
            }
            cx.notify();
        });
    }

    fn scene(wireframe: bool) -> Scene {
        let mut scene = Scene::new().with_actor(
            Actor::new(torus(36, 18))
                .coloured_by("height", TransferFunction::viridis([-0.45, 0.45]))
                .wireframe(wireframe),
        );
        // Darker than the panel fill, so the mesh reads as a viewport.
        scene.background = [0.09, 0.09, 0.12, 1.0];
        scene
    }
}

#[cfg(feature = "viz")]
impl Render for View3d {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let hint = self
            .view
            .read(cx)
            .last_error()
            .map_or_else(
                || "drag to orbit · wheel to zoom".to_string(),
                str::to_owned,
            );
        let transport = self.view.read(cx).presenter_description();
        if self.logged_transport.as_deref() != Some(transport.as_str()) {
            println!("3D view transport: {transport}");
            self.logged_transport = Some(transport.clone());
        }
        let toolbar = row()
            .child(lw::ToolButton::new("v3-fit", "Fit").on_click(tap(
                &w,
                |this: &mut View3d, _, cx| {
                    this.view.update(cx, |view, cx| {
                        view.fit();
                        cx.notify();
                    });
                },
            )))
            .child(
                lw::ToolButton::new("v3-wire", "Wireframe")
                    .checked(self.wireframe)
                    .on_click(tap(&w, |this: &mut View3d, _, cx| {
                        this.wireframe = !this.wireframe;
                        let wireframe = this.wireframe;
                        this.view.update(cx, |view, cx| {
                            for actor in &mut view.scene_mut().actors {
                                actor.wireframe = wireframe;
                            }
                            cx.notify();
                        });
                    })),
            );
        #[cfg(feature = "wgpu")]
        let toolbar = toolbar.child(
            lw::ToolButton::new("v3-gpu", "GPU")
                .checked(self.gpu == View3dGpu::Readback)
                .on_click(tap(&w, |this: &mut View3d, _, cx| {
                    let next = if this.gpu == View3dGpu::Readback {
                        View3dGpu::Cpu
                    } else {
                        View3dGpu::Readback
                    };
                    this.set_gpu(next, cx);
                })),
        );
        #[cfg(all(windows, feature = "gpui-fast", feature = "shared-texture"))]
        let toolbar = toolbar.child(
            lw::ToolButton::new("v3-shared", "GPU (zero-copy)")
                .checked(self.gpu == View3dGpu::Shared)
                .on_click(tap(&w, |this: &mut View3d, _, cx| {
                    let next = if this.gpu == View3dGpu::Shared {
                        View3dGpu::Cpu
                    } else {
                        View3dGpu::Shared
                    };
                    this.set_gpu(next, cx);
                })),
        );
        let toolbar = toolbar
            .child(div().flex_1())
            .child(div().text_color(muted(&style)).child(transport));
        pane(&style)
            .child(toolbar)
            .child(
                framed(&style)
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, _| {
                            this.drag = Some(event.position);
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        let Some(last) = this.drag else {
                            return;
                        };
                        this.drag = Some(event.position);
                        let dx = f32::from(event.position.x - last.x);
                        let dy = f32::from(event.position.y - last.y);
                        this.view.update(cx, |view, cx| {
                            view.orbit(dx * 0.01, -dy * 0.01);
                            cx.notify();
                        });
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.drag = None),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.drag = None),
                    )
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                        let steps = match event.delta {
                            ScrollDelta::Pixels(delta) => f32::from(delta.y) / 40.0,
                            ScrollDelta::Lines(delta) => delta.y,
                            // Backends that page at a time: one notch is enough.
                            _ => 1.0,
                        };
                        let factor = if steps >= 0.0 { 1.0 / 0.92 } else { 0.92 };
                        this.view.update(cx, |view, cx| {
                            view.dolly(factor);
                            cx.notify();
                        });
                    }))
                    .child(self.view.clone()),
            )
            .child(div().text_color(muted(&style)).child(hint))
    }
}

// ---------------------------------------------------------------------------
// 2D Graphs
// ---------------------------------------------------------------------------

/// One plotted series: an x label and a value.
#[cfg(feature = "viz")]
type Curve = Vec<(SharedString, f64)>;

/// A unit-height peak: the shape a spectral line has.
#[cfg(feature = "viz")]
fn lorentzian(x: f64, centre: f64, width: f64) -> f64 {
    let offset = (x - centre) / width;
    1.0 / (1.0 + offset * offset)
}

#[cfg(feature = "viz")]
struct Graphs {
    focus: FocusHandle,
    grid: bool,
    /// 4,096-bin spectrum on the reusable streaming plot.
    spectrum: Entity<LinePlot>,
    /// A 25 Hz series fed by a timer, to show the plot streaming.
    live: Entity<LinePlot>,
    live_sample: usize,
    timer: bool,
    /// Two-peak field drawn as px isolines with pan/zoom.
    contour: Entity<ChartView>,
    calibration: Curve,
    channels: Curve,
    status: SharedString,
    /// Re-styles both plots when the active gpui-kit theme changes.
    _theme_subscription: Subscription,
}

#[cfg(feature = "viz")]
dock_panel!(Graphs, "2D Graphs", "chart-line");

#[cfg(feature = "viz")]
impl Graphs {
    const SPECTRUM_BINS: u32 = 4096;
    const WAVELENGTH: (f64, f64) = (400.0, 1400.0);
    const FIELD_DOMAIN: (f64, f64) = (-2.0, 2.0);
    /// Seconds between streaming samples.
    const LIVE_STEP: f64 = 0.04;
    /// Seconds of the live series kept in view.
    const LIVE_WINDOW: f64 = 8.0;
    /// Samples kept in memory, four times the visible window.
    const LIVE_SAMPLES: usize = 2_000;

    fn new(cx: &mut Context<Self>) -> Self {
        let plot_style = PlotStyle::from_theme(cx.theme());
        let mut spectrum = LinePlot::new(plot_style.clone());
        let series = spectrum.add_series("luminance");
        let wavelength = LinearScale::new().range(Self::WAVELENGTH.0, Self::WAVELENGTH.1);
        spectrum.extend(
            series,
            (0..Self::SPECTRUM_BINS).map(|index| {
                let sample = f64::from(index) / f64::from(Self::SPECTRUM_BINS - 1);
                let intensity =
                    0.08 + lorentzian(sample, 0.31, 0.035) + 0.55 * lorentzian(sample, 0.66, 0.06);
                (wavelength.scale(sample), intensity)
            }),
        );
        spectrum.set_x_domain([Self::WAVELENGTH.0, Self::WAVELENGTH.1]);
        spectrum.set_y_domain(Some([0.0, 1.05]));

        let mut live = LinePlot::new(plot_style);
        let live_series = live.add_series("sensor");
        live.set_capacity(live_series, Some(Self::LIVE_SAMPLES));
        live.set_x_domain([0.0, Self::LIVE_WINDOW]);
        live.set_follow_window(Some(Self::LIVE_WINDOW));
        let spectrum = cx.new(|_| spectrum);
        let live = cx.new(|_| live);
        let _theme_subscription = cx.observe_global::<Theme>(|graphs, cx| {
            let style = PlotStyle::from_theme(cx.theme());
            graphs
                .spectrum
                .update(cx, |plot, _| plot.set_style(style.clone()));
            graphs.live.update(cx, |plot, _| plot.set_style(style));
        });

        const GRID_SIZE: u32 = 64;
        let (min, max) = Self::FIELD_DOMAIN;
        let axis = LinearScale::new()
            .domain(0.0, f64::from(GRID_SIZE - 1))
            .range(min, max);
        let values: Vec<_> = (0..GRID_SIZE)
            .flat_map(|row| {
                let y = axis.scale(f64::from(row));
                let axis = &axis;
                (0..GRID_SIZE).map(move |column| {
                    let x = axis.scale(f64::from(column));
                    (-((x + 0.65).powi(2) + (y + 0.3).powi(2)) / 0.32).exp()
                        + 0.85 * (-((x - 0.65).powi(2) + (y - 0.4).powi(2)) / 0.48).exp()
                })
            })
            .collect();
        let levels = LogScale::new().domain(0.15, 0.8);
        let thresholds: Vec<_> = (0..5)
            .filter_map(|index| levels.invert(f64::from(index) / 4.0))
            .collect();
        let coords: Vec<f64> = (0..GRID_SIZE)
            .map(|index| min + (max - min) * f64::from(index) / f64::from(GRID_SIZE - 1))
            .collect();
        let contour = chart_px::isoline(&values, GRID_SIZE as usize, GRID_SIZE as usize)
            .x(&coords)
            .y(&coords)
            .levels(thresholds)
            .x_range(min, max)
            .y_range(min, max)
            .color_scale(chart_px::ColorScale::Viridis)
            .stroke_width(1.4)
            .build(cx)
            .expect("contour demo grid is valid");

        // A short calibration run, drawn as dots along its fit.
        let calibration = (0..14)
            .map(|i| {
                let x = i as f64 / 13.0;
                let noise = if i % 3 == 0 { 0.04 } else { -0.03 };
                (SharedString::from(format!("{}", 20 + i * 5)), 0.15 + 0.7 * x + noise)
            })
            .collect();
        // Per-channel power, drawn as bars.
        let channels = ["Ch 1", "Ch 2", "Ch 3", "Ch 4", "Ch 5", "Ch 6", "Ch 7", "Ch 8"]
            .into_iter()
            .zip([42.0, 58.0, 51.0, 73.0, 66.0, 84.0, 78.0, 61.0])
            .map(|(name, value)| (SharedString::from(name), value))
            .collect();
        Self {
            focus: cx.focus_handle(),
            grid: true,
            spectrum,
            live,
            live_sample: 0,
            timer: false,
            contour,
            calibration,
            channels,
            status: SharedString::from(
                "drag to box zoom · middle-drag to pan · wheel to zoom · Ctrl+drag axis zoom",
            ),
            _theme_subscription,
        }
    }

    /// Starts the 25 Hz timer that streams samples into the live plot, once.
    fn start_timer(&mut self, cx: &mut Context<Self>) {
        if self.timer {
            return;
        }
        self.timer = true;
        let interval = std::time::Duration::from_secs_f64(Self::LIVE_STEP);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                if this
                    .update(cx, |graphs, cx| {
                        graphs.tick(cx);
                    })
                    .is_err()
                {
                    // The pane is gone; stop streaming.
                    break;
                }
            }
        })
        .detach();
    }

    /// Appends one sample to the live series and notifies only that plot.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let sample = self.live_sample;
        self.live_sample += 1;
        let t = sample as f64 * Self::LIVE_STEP;
        // Deterministic pseudo-noise: the demo needs no clock or RNG crate.
        let hashed = (sample as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40;
        let noise = (hashed as f64 / f64::from(1u32 << 24) - 0.5) * 0.12;
        let value = 0.62 * (t * 1.9).sin() + 0.24 * (t * 6.1 + 0.7).sin() + noise;
        self.live.update(cx, |plot, cx| {
            plot.push(0, t, value);
            cx.notify();
        });
    }

    /// Applies the Grid toggle to the two streaming line plots.
    fn set_grid(&self, cx: &mut Context<Self>, grid: bool) {
        self.spectrum.update(cx, |plot, _| plot.set_grid(grid));
        self.live.update(cx, |plot, _| plot.set_grid(grid));
    }

    /// Writes the spectrum plot as SVG next to the build output.
    fn export_svg(&mut self, cx: &mut Context<Self>) {
        let path = std::path::Path::new("target/lace-spectrum.svg");
        let svg = self.spectrum.update(cx, |plot, _| plot.to_svg(900, 320));
        self.status = match std::fs::write(path, svg) {
            Ok(()) => SharedString::from(format!("wrote {}", path.display())),
            Err(error) => SharedString::from(format!("SVG export failed: {error}")),
        };
    }
}

#[cfg(feature = "viz")]
impl Render for Graphs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.start_timer(cx);
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let status = self.status.clone();
        let plot = |title: SharedString, chart: AnyElement| {
            framed(&style)
                .flex()
                .flex_col()
                .gap(px(6.))
                .p(px(8.))
                .h(px(210.))
                .flex_none()
                .child(title)
                .child(div().flex_1().min_h_0().child(chart))
        };
        scroll_pane_bar("graphs-scroll", &style, lw::ScrollbarVisibility::Scrolling)
            .child(
                row()
                    .child(
                        lw::ToolButton::new("gr-grid", "Grid")
                            .checked(self.grid)
                            .on_click(tap(&w, |g: &mut Graphs, _, cx| {
                                g.grid = !g.grid;
                                let grid = g.grid;
                                g.set_grid(cx, grid);
                            })),
                    )
                    .child(lw::ToolButton::new("gr-fit", "Fit").on_click(tap(
                        &w,
                        |g: &mut Graphs, _, cx| {
                            g.spectrum.update(cx, |plot, _| plot.fit_x());
                            g.live.update(cx, |plot, cx| {
                                plot.fit_x();
                                cx.notify();
                            });
                        },
                    )))
                    .child(lw::ToolButton::new("gr-svg", "SVG").on_click(tap(
                        &w,
                        |g: &mut Graphs, _, cx| {
                            g.export_svg(cx);
                            cx.notify();
                        },
                    )))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_color(muted(&style))
                            .child(status.clone()),
                    ),
            )
            .child(plot(
                SharedString::from("Spectrum · 4,096 bins · 400–1,400 nm · LTTB per pixel"),
                self.spectrum.clone().into_any_element(),
            ))
            .child(plot(
                SharedString::from("Live · 25 Hz streaming series · 8 s window"),
                self.live.clone().into_any_element(),
            ))
            .child(plot(
                SharedString::from("Contours · two Gaussian peaks · px isolines"),
                self.contour.clone().into_any_element(),
            ))
            .child(plot(
                SharedString::from("Calibration · 14 points"),
                LineChart::new(self.calibration.clone())
                    .id("graphs-calibration")
                    .x(|item| item.0.clone())
                    .y(|item| item.1)
                    .name("Calibration")
                    .dot()
                    .grid(self.grid)
                    .tick_margin(2)
                    .y_tick_count(4)
                    .accessibility_label("Calibration points along a linear fit")
                    .into_any_element(),
            ))
            .child(plot(
                SharedString::from("Channel power"),
                BarChart::new(self.channels.clone())
                    .id("graphs-channels")
                    .band(|item| item.0.clone())
                    .value(|item| item.1)
                    .name("Channel power")
                    .value_axis(true)
                    .value_tick_count(3)
                    .grid(self.grid)
                    .accessibility_label("Per-channel power, eight channels")
                    .into_any_element(),
            ))
    }
}

// ---------------------------------------------------------------------------
// Charts: the gpui-px-style builders in lace-viz-gpui::px
// ---------------------------------------------------------------------------

#[cfg(feature = "viz")]
struct Charts {
    focus: FocusHandle,
    charts: Vec<(String, Entity<ChartView>)>,
}

#[cfg(feature = "viz")]
dock_panel!(Charts, "Charts", "chart-column");

#[cfg(feature = "viz")]
impl Charts {
    fn new(cx: &mut Context<Self>) -> Self {
        let line_data: Vec<(f64, f64)> = (0..256)
            .map(|index| {
                let t = f64::from(index) / 255.0;
                (t, (-t * 2.5).exp() * (t * 18.0).sin())
            })
            .collect();
        let line = chart_px::line(&line_data)
            .x(|point| point.0)
            .y(|point| point.1)
            .label("response")
            .x_label("time")
            .y_label("amplitude")
            .title("Line · damped response")
            .build(cx)
            .expect("line demo data is valid");

        let scatter_data: Vec<(f64, f64)> = (0..28)
            .map(|index| {
                let x = f64::from(index) / 27.0;
                let noise = (f64::from((index * 37) % 13) / 13.0 - 0.5) * 0.14;
                (x, 0.18 + 0.68 * x + noise)
            })
            .collect();
        let scatter_colors: Vec<f64> = scatter_data.iter().map(|point| point.1).collect();
        let scatter = chart_px::scatter(&scatter_data)
            .x(|point| point.0)
            .y(|point| point.1)
            .point_radius(4.0)
            .sizes(&scatter_colors)
            .size_range(2.5, 8.0)
            .point_colors(&scatter_colors)
            .color_scale(chart_px::ColorScale::Viridis)
            .show_colorbar(true)
            .label("channels")
            .annotation(chart_px::ChartAnnotation::hline(
                "limit",
                "limit 0.7",
                0.7,
            ))
            .title("Scatter · size + colour mapping + annotation")
            .build(cx)
            .expect("scatter demo data is valid");

        let log_data: Vec<(f64, f64)> = (0..120)
            .map(|index| {
                let t = f64::from(index) / 119.0;
                let frequency = 20.0_f64.powf(t * 3.0);
                (frequency, 1.0 / (1.0 + (frequency / 800.0).powf(1.5)))
            })
            .collect();
        let log_line = chart_px::line(&log_data)
            .x(|point| point.0)
            .y(|point| point.1)
            .x_scale(chart_px::ScaleType::Log)
            .stroke_width(2.0)
            .show_points(true)
            .label("low-pass")
            .x_label("frequency (Hz)")
            .y_label("gain")
            .title("Line · log axis · legend · points")
            .build(cx)
            .expect("log line demo data is valid");

        let dual_x: Vec<f64> = (0..80).map(|index| f64::from(index) * 0.125).collect();
        let dual_temperature: Vec<(f64, f64)> = dual_x
            .iter()
            .map(|x| {
                (
                    *x,
                    21.0 + 6.0 * (0.85 * x).sin() + 0.18 * x
                        + 0.4 * (3.1 * x).cos(),
                )
            })
            .collect();
        let dual_pressure: Vec<f64> = dual_x
            .iter()
            .map(|x| {
                40.0 * (0.35 * x + 0.4).exp()
                    * (1.15 + 0.55 * (1.7 * x + 0.3).sin())
            })
            .collect();
        let dual = chart_px::dual_axis(&dual_temperature)
            .x(|point| point.0)
            .y(|point| point.1)
            .label("temperature")
            .add_right_series("pressure", &dual_x, &dual_pressure)
            .y2_scale(chart_px::ScaleType::Log)
            .x_label("time (s)")
            .y_label("temperature (°C)")
            .y2_label("pressure (Pa, log)")
            .stroke_width(1.8)
            .show_points(true)
            .title("Dual axis · temperature (left, linear) + pressure (right, log)")
            .build(cx)
            .expect("dual-axis demo data is valid");

        let channels: Vec<(String, f64)> = ["Ch 1", "Ch 2", "Ch 3", "Ch 4", "Ch 5", "Ch 6", "Ch 7", "Ch 8"]
            .into_iter()
            .zip([42.0, 58.0, 51.0, 73.0, 66.0, 84.0, 78.0, 61.0])
            .map(|(name, value)| (name.to_string(), value))
            .collect();
        let bar = chart_px::bar(&channels)
            .x(|item| item.0.clone())
            .y(|item| item.1)
            .add_series("reference", &[38.0, 52.0, 47.0, 65.0, 60.0, 74.0, 70.0, 55.0])
            .label("measured")
            .mode(chart_px::BarMode::Grouped)
            .title("Bar · channel power")
            .build(cx)
            .expect("bar demo data is valid");

        let area_data: Vec<(f64, f64)> = (0..40)
            .map(|index| {
                let t = f64::from(index) / 39.0;
                (t, 0.35 + 0.25 * (t * 9.0).sin())
            })
            .collect();
        let area_x: Vec<f64> = area_data.iter().map(|point| point.0).collect();
        let area_y2: Vec<f64> = area_x
            .iter()
            .map(|x| 0.22 + 0.18 * (x * 14.0 + 0.8).cos())
            .collect();
        let area = chart_px::area(&area_data)
            .x(|point| point.0)
            .y(|point| point.1)
            .add_series("carrier", &area_x, &area_y2)
            .label("band A")
            .mode(chart_px::AreaMode::Stacked)
            .title("Area · stacked carriers")
            .build(cx)
            .expect("area demo data is valid");

        let hist_data: Vec<f64> = (0..480)
            .map(|index| {
                let t = f64::from(index);
                (t * 0.37).sin() + 0.55 * (t * 0.91 + 0.4).sin() + 0.25 * (t * 1.73).cos()
            })
            .collect();
        let histogram = chart_px::histogram(&hist_data)
            .x(|value| *value)
            .bins(24)
            .histnorm(chart_px::HistNorm::Probability)
            .label("samples")
            .x_label("level")
            .y_label("probability")
            .title("Histogram · 24 bins")
            .build(cx)
            .expect("histogram demo data is valid");

        const HEAT_W: usize = 36;
        const HEAT_H: usize = 22;
        let heat_z: Vec<f64> = (0..HEAT_H)
            .flat_map(|row| {
                (0..HEAT_W).map(move |col| {
                    let x = col as f64 / (HEAT_W - 1) as f64 * 2.4 - 1.2;
                    let y = row as f64 / (HEAT_H - 1) as f64 * 2.4 - 1.2;
                    (-((x + 0.45).powi(2) + (y + 0.2).powi(2)) / 0.18).exp()
                        + 0.8 * (-((x - 0.5).powi(2) + (y - 0.35).powi(2)) / 0.3).exp()
                        + 0.12 * (x * 5.0 + y * 4.0).sin()
                })
            })
            .collect();
        let heatmap = chart_px::heatmap(&heat_z, HEAT_W, HEAT_H)
            .color_scale(chart_px::ColorScale::Viridis)
            .show_colorbar(true)
            .x_label("x")
            .y_label("y")
            .title("Heatmap · two-peak field")
            .build(cx)
            .expect("heatmap demo data is valid");

        let box_data: Vec<(f64, f64)> = (0..320)
            .map(|index| {
                let bin = f64::from(index % 40) / 39.0;
                let wave = f64::from((index * 7) % 23) / 23.0;
                (bin, 0.35 + 0.4 * wave + 0.25 * (bin * 6.0).sin())
            })
            .collect();
        let boxplot = chart_px::boxplot(&box_data)
            .x(|point| point.0)
            .y(|point| point.1)
            .bins(8)
            .title("Box · quartiles, whiskers and outliers")
            .build(cx)
            .expect("boxplot demo data is valid");

        let pie_values = [32.0, 24.0, 18.0, 14.0, 12.0];
        let pie_labels = ["Carrier", "Sideband", "Harmonic", "Noise", "Other"];
        let pie = chart_px::donut(&pie_values)
            .labels(&pie_labels)
            .hole(0.45)
            .pad_angle(0.03)
            .title("Donut · share by component")
            .build(cx)
            .expect("pie demo data is valid");

        const FIELD_W: usize = 24;
        const FIELD_H: usize = 18;
        let field_z: Vec<f64> = (0..FIELD_H)
            .flat_map(|row| {
                (0..FIELD_W).map(move |col| {
                    let x = col as f64 / (FIELD_W - 1) as f64 * 2.6 - 1.3;
                    let y = row as f64 / (FIELD_H - 1) as f64 * 2.6 - 1.3;
                    (-((x + 0.45).powi(2) + (y + 0.2).powi(2)) / 0.28).exp()
                        + 0.8 * (-((x - 0.5).powi(2) + (y - 0.4).powi(2)) / 0.42).exp()
                })
            })
            .collect();
        let contour = chart_px::contour(&field_z, FIELD_W, FIELD_H)
            .thresholds(vec![0.05, 0.2, 0.4, 0.6, 0.8, 0.98])
            .color_scale(chart_px::ColorScale::Inferno)
            .show_colorbar(true)
            .title("Contour · marching-squares bands")
            .build(cx)
            .expect("contour demo data is valid");
        let isoline = chart_px::isoline(&field_z, FIELD_W, FIELD_H)
            .levels(vec![0.1, 0.25, 0.45, 0.65, 0.85])
            .color_scale(chart_px::ColorScale::Viridis)
            .stroke_width(1.8)
            .title("Isoline · level lines from d3 contour")
            .build(cx)
            .expect("isoline demo data is valid");

        let treemap_root = chart_px::TreemapNode::new("Root", 0.0)
            .add_child(chart_px::TreemapNode::new("Alpha", 38.0))
            .add_child(chart_px::TreemapNode::new("Beta", 27.0))
            .add_child(chart_px::TreemapNode::new("Gamma", 19.0))
            .add_child(chart_px::TreemapNode::new("Delta", 16.0));
        let treemap = chart_px::treemap(&treemap_root)
            .title("Treemap · squarified hierarchy")
            .padding(2.0)
            .build(cx)
            .expect("treemap demo data is valid");

        let mesh = chart_px::mesh_plot(torus(18, 9))
            .color_scale("height", chart_px::ColorScale::Viridis)
            .wireframe(true)
            .title("Mesh · torus from scene3d + SceneView")
            .build(cx)
            .expect("mesh demo data is valid");

        const SURF_W: usize = 32;
        const SURF_H: usize = 22;
        let surf_z: Vec<f64> = (0..SURF_H)
            .flat_map(|row| {
                (0..SURF_W).map(move |col| {
                    let x = col as f64 / (SURF_W - 1) as f64 * 4.0 - 2.0;
                    let y = row as f64 / (SURF_H - 1) as f64 * 3.0 - 1.5;
                    (x * 1.6).sin() * (y * 1.9).cos() * 0.55
                        + (-((x * x + y * y) / 2.5)).exp() * 0.7
                })
            })
            .collect();
        let surface = chart_px::surface3d(&surf_z, SURF_W, SURF_H)
            .color_scale(chart_px::ColorScale::Viridis)
            .wireframe(true)
            .title("Surface3D · height field mesh")
            .build(cx)
            .expect("surface3d demo data is valid");

        let facet_data: Vec<(f64, f64)> = (0..18)
            .map(|index| {
                let x = f64::from(index) / 17.0;
                (x, 0.2 + 0.6 * x + f64::from((index * 5) % 7) / 42.0)
            })
            .collect();
        let facet_channels: Vec<(String, f64)> = ["A", "B", "C", "D", "E"]
            .into_iter()
            .zip([4.0, 7.0, 5.0, 9.0, 6.0])
            .map(|(name, value)| (name.to_string(), value))
            .collect();
        let facet = chart_px::facet_grid(2, 2)
            .title("Facet grid · small multiples (hover any cell)")
            .gap(10.0)
            .cell(
                0,
                0,
                chart_px::scatter(&facet_data)
                    .x(|point| point.0)
                    .y(|point| point.1)
                    .label("trend")
                    .title("scatter"),
            )
            .cell(
                0,
                1,
                chart_px::bar(&facet_channels)
                    .x(|item| item.0.clone())
                    .y(|item| item.1)
                    .title("bars"),
            )
            .cell(
                1,
                0,
                chart_px::area(&facet_data)
                    .x(|point| point.0)
                    .y(|point| point.1)
                    .title("area"),
            )
            .cell(
                1,
                1,
                chart_px::histogram(&hist_data)
                    .x(|value| *value)
                    .bins(10)
                    .title("histogram"),
            )
            .build(cx)
            .expect("facet demo data is valid");

        let violin_categories = ["Low", "Mid", "High", "Peak"];
        let violin_groups: Vec<Vec<f64>> = (0..4)
            .map(|group| {
                (0..28)
                    .map(|index| {
                        let t = f64::from(index) / 27.0;
                        let phase = group as f64 * 0.7;
                        group as f64 * 2.0
                            + 0.9 * (t * 8.0 + phase).sin()
                            + f64::from((index * 7 + group * 3) % 11) / 11.0 * 0.6
                    })
                    .collect()
            })
            .collect();
        let violin_chart = chart_px::violin(&violin_categories, &violin_groups)
            .show_points(true)
            .color_scale(chart_px::ColorScale::Viridis)
            .title("Violin · KDE silhouettes and quartile boxes")
            .build(cx)
            .expect("violin demo data is valid");

        let ridge_labels = ["row A", "row B", "row C", "row D", "row E"];
        let ridge_series: Vec<Vec<f64>> = (0..5)
            .map(|row| {
                (0..32)
                    .map(|index| {
                        let t = f64::from(index) / 31.0;
                        row as f64 * 0.35
                            + 0.25
                            + 0.18 * (t * 8.0 + row as f64 * 0.55).sin()
                            + f64::from((index * 5 + row * 2) % 7) / 7.0 * 0.12
                    })
                    .collect()
            })
            .collect();
        let ridgeline_chart = chart_px::ridgeline(&ridge_labels, &ridge_series)
            .overlap(0.7)
            .color_scale(chart_px::ColorScale::Plasma)
            .title("Ridgeline · overlapping KDE rows")
            .build(cx)
            .expect("ridgeline demo data is valid");

        let hexbin_data: Vec<(f64, f64)> = (0..180)
            .map(|index| {
                let t = f64::from(index) / 179.0;
                (
                    t * 4.0 + 0.4 * (t * 13.0).sin(),
                    (t * 9.0).cos() + 0.35 * (t * 17.0).sin(),
                )
            })
            .collect();
        let hexbin_x: Vec<f64> = hexbin_data.iter().map(|point| point.0).collect();
        let hexbin_y: Vec<f64> = hexbin_data.iter().map(|point| point.1).collect();
        let hexbin_chart = chart_px::hexbin(&hexbin_x, &hexbin_y)
            .radius(17.0)
            .color_scale(chart_px::ColorScale::Viridis)
            .title("Hexbin · 2D hexagonal density")
            .build(cx)
            .expect("hexbin demo data is valid");

        let density_data: Vec<(f64, f64)> = (0..140)
            .map(|index| {
                let t = f64::from(index) / 139.0;
                let angle = t * 7.0;
                let radius = 0.4 + 0.5 * t;
                (
                    radius * angle.cos() + 0.1 * (t * 19.0).sin(),
                    radius * angle.sin() + 0.1 * (t * 13.0).cos(),
                )
            })
            .collect();
        let density_x: Vec<f64> = density_data.iter().map(|point| point.0).collect();
        let density_y: Vec<f64> = density_data.iter().map(|point| point.1).collect();
        let density_chart = chart_px::density_contour(&density_x, &density_y)
            .grid_size(40, 40)
            .thresholds(7)
            .show_points(true)
            .color_scale(chart_px::ColorScale::Inferno)
            .title("Density contour · 2D KDE")
            .build(cx)
            .expect("density contour demo data is valid");

        let hierarchy_root = chart_px::HierarchyInputNode::branch(
            "Root",
            [
                chart_px::HierarchyInputNode::branch(
                    "A",
                    [
                        chart_px::HierarchyInputNode::new("A1", 12.0),
                        chart_px::HierarchyInputNode::new("A2", 8.0),
                    ],
                ),
                chart_px::HierarchyInputNode::branch(
                    "B",
                    [
                        chart_px::HierarchyInputNode::new("B1", 6.0),
                        chart_px::HierarchyInputNode::new("B2", 4.0),
                        chart_px::HierarchyInputNode::new("B3", 5.0),
                    ],
                ),
                chart_px::HierarchyInputNode::new("C", 10.0),
            ],
        );
        let sunburst_chart = chart_px::sunburst(&hierarchy_root)
            .hole(0.2)
            .color_scale(chart_px::ColorScale::Viridis)
            .title("Sunburst · radial hierarchy partition")
            .build(cx)
            .expect("sunburst demo data is valid");
        let icicle_chart = chart_px::icicle(&hierarchy_root)
            .padding(2.0)
            .color_scale(chart_px::ColorScale::Plasma)
            .title("Icicle · rectangular hierarchy partition")
            .build(cx)
            .expect("icicle demo data is valid");
        let pack_chart = chart_px::pack(&hierarchy_root)
            .padding(4.0)
            .color_scale(chart_px::ColorScale::Viridis)
            .title("Pack · nested tangent circles")
            .build(cx)
            .expect("pack demo data is valid");
        let tree_chart = chart_px::dendrogram(&hierarchy_root)
            .orientation(chart_px::TreeOrientation::LeftRight)
            .colors(&[0x4c78a8, 0xf58518, 0x54a24b])
            .title("Dendrogram · cluster tree layout")
            .build(cx)
            .expect("tree demo data is valid");

        let voronoi_x: Vec<f64> = (0..18)
            .map(|index| {
                let t = f64::from(index);
                (t * 0.9).sin() + 0.35 * (t * 2.1).cos()
            })
            .collect();
        let voronoi_y: Vec<f64> = (0..18)
            .map(|index| {
                let t = f64::from(index);
                (t * 1.3).cos() + 0.3 * (t * 0.7).sin()
            })
            .collect();
        let voronoi_values: Vec<f64> = (0..18)
            .map(|index| {
                let t = f64::from(index) / 17.0;
                0.5 + 0.5 * (t * 9.0).sin()
            })
            .collect();
        let voronoi_chart = chart_px::voronoi(&voronoi_x, &voronoi_y)
            .values(&voronoi_values)
            .show_delaunay(true)
            .color_scale(chart_px::ColorScale::Viridis)
            .title("Voronoi · clipped tessellation + Delaunay edges")
            .build(cx)
            .expect("voronoi demo data is valid");

        let sankey_nodes = ["Inputs", "Build", "Test", "Ship", "Loss"];
        let sankey_links = [
            (0, 1, 40.0),
            (0, 2, 12.0),
            (1, 2, 18.0),
            (1, 3, 22.0),
            (2, 3, 20.0),
            (2, 4, 8.0),
        ];
        let sankey_chart = chart_px::sankey(&sankey_nodes, &sankey_links)
            .node_padding(14.0)
            .colors(&[0x4c78a8, 0xf58518, 0x54a24b, 0xe45756, 0x72b7b2])
            .title("Sankey · flow diagram")
            .build(cx)
            .expect("sankey demo data is valid");

        let chord_labels = ["A", "B", "C", "D", "E"];
        let chord_matrix = vec![
            vec![0.0, 6.0, 2.0, 0.0, 3.0],
            vec![4.0, 0.0, 3.0, 1.0, 2.0],
            vec![1.0, 2.0, 0.0, 4.0, 0.0],
            vec![0.0, 1.0, 3.0, 0.0, 5.0],
            vec![2.0, 0.0, 1.0, 3.0, 0.0],
        ];
        let chord_chart = chart_px::chord(&chord_labels, &chord_matrix)
            .pad_angle(0.06)
            .colors(&[
                0x4c78a8, 0xf58518, 0x54a24b, 0xe45756, 0x72b7b2,
            ])
            .title("Chord · group flows")
            .build(cx)
            .expect("chord demo data is valid");

        let network_nodes = [
            "hub", "alpha", "beta", "gamma", "delta", "epsilon", "zeta",
        ];
        let network_edges = [
            (0, 1),
            (0, 2),
            (0, 3),
            (1, 4),
            (2, 5),
            (3, 6),
            (4, 5),
            (5, 6),
        ];
        let network_groups = [0, 1, 1, 2, 1, 2, 2];
        let network_sizes = [10.0, 7.0, 8.0, 7.0, 6.0, 6.0, 6.0];
        let network_weights = [3.0, 2.0, 2.5, 1.5, 2.0, 2.2, 1.0, 1.8];
        let network_chart = chart_px::network(&network_nodes, &network_edges)
            .node_groups(&network_groups)
            .node_sizes(&network_sizes)
            .edge_weights(&network_weights)
            .colors(&[0x4c78a8, 0xf58518, 0x54a24b])
            .iterations(120)
            .title("Network · deterministic force layout")
            .build(cx)
            .expect("network demo data is valid");

        let line3d_data: Vec<(f64, f64, f64)> = (0..54)
            .map(|index| {
                let t = f64::from(index) / 53.0;
                let angle = t * std::f64::consts::TAU * 2.5;
                let radius = 0.7 + 0.35 * t;
                (
                    radius * angle.cos(),
                    radius * angle.sin(),
                    t * 2.4 - 1.2,
                )
            })
            .collect();
        let line3d_x: Vec<f64> = line3d_data.iter().map(|point| point.0).collect();
        let line3d_y: Vec<f64> = line3d_data.iter().map(|point| point.1).collect();
        let line3d_z: Vec<f64> = line3d_data.iter().map(|point| point.2).collect();
        let line3d_chart = chart_px::line3d(&line3d_x, &line3d_y, &line3d_z)
            .color_values(&line3d_z)
            .color_scale(chart_px::ColorScale::Plasma)
            .stroke_width(2.6)
            .show_points(true)
            .title("Line3D · helix via scene3d/SceneView")
            .build(cx)
            .expect("line3d demo data is valid");

        let scatter3d_data: Vec<(f64, f64, f64)> = (0..42)
            .map(|index| {
                let i = f64::from(index);
                let y = 1.0 - (i / 41.0) * 2.0;
                let r = (1.0 - y * y).max(0.0).sqrt();
                let theta = i * 2.399_963_229_7;
                (r * theta.cos(), y, r * theta.sin())
            })
            .collect();
        let scatter3d_x: Vec<f64> = scatter3d_data.iter().map(|point| point.0).collect();
        let scatter3d_y: Vec<f64> = scatter3d_data.iter().map(|point| point.1).collect();
        let scatter3d_z: Vec<f64> = scatter3d_data.iter().map(|point| point.2).collect();
        let scatter3d_sizes: Vec<f64> = scatter3d_z
            .iter()
            .map(|z| 4.0 + (z.abs() * 3.2))
            .collect();
        let scatter3d_chart = chart_px::scatter3d(&scatter3d_x, &scatter3d_y, &scatter3d_z)
            .color_values(&scatter3d_z)
            .color_scale(chart_px::ColorScale::Viridis)
            .point_sizes(&scatter3d_sizes)
            .title("Scatter3D · spherical point cloud")
            .build(cx)
            .expect("scatter3d demo data is valid");

        let radar_chart = chart_px::radar(
            &["Bass", "Low mid", "Mid", "High mid", "Treble"],
            &[0.9, 0.75, 0.6, 0.72, 0.85],
        )
        .label("measured")
        .add_series("target", &[0.8, 0.8, 0.7, 0.65, 0.9], 0xf58518)
        .title("Radar · multi-axis response")
        .build(cx)
        .expect("radar demo data is valid");

        Self {
            focus: cx.focus_handle(),
            charts: vec![
                ("Line · streaming LinePlot + viewport decimation".to_string(), line),
                ("Line · log x axis · legend · points · tooltip".to_string(), log_line),
                ("Dual axis · left linear + right log · click series or axis".to_string(), dual),
                ("Scatter · size + colour mapping · annotation · interactions".to_string(), scatter),
                ("Bar · grouped series".to_string(), bar),
                ("Area · stacked series".to_string(), area),
                ("Histogram · probability bins".to_string(), histogram),
                ("Heatmap · Viridis colour scale".to_string(), heatmap),
                ("Box · quartiles, whiskers and outliers".to_string(), boxplot),
                ("Donut · labels, callouts and legend".to_string(), pie),
                ("Contour · filled marching-squares bands".to_string(), contour),
                ("Isoline · level lines".to_string(), isoline),
                ("Treemap · squarified hierarchy".to_string(), treemap),
                ("Mesh · torus via scene3d/SceneView".to_string(), mesh),
                ("Surface3D · height field via scene3d/SceneView".to_string(), surface),
                ("Facet grid · small multiples".to_string(), facet),
                ("Violin · KDE silhouettes + quartile boxes".to_string(), violin_chart),
                ("Ridgeline · overlapping density rows".to_string(), ridgeline_chart),
                ("Radar · multi-axis polar chart".to_string(), radar_chart),
                ("Hexbin · hexagonal 2D density".to_string(), hexbin_chart),
                ("Density contour · 2D KDE bands".to_string(), density_chart),
                ("Sunburst · radial hierarchy".to_string(), sunburst_chart),
                ("Icicle · rectangular partition".to_string(), icicle_chart),
                ("Pack · nested circles".to_string(), pack_chart),
                ("Dendrogram · cluster tree".to_string(), tree_chart),
                ("Voronoi · clipped tessellation".to_string(), voronoi_chart),
                ("Sankey · flow diagram".to_string(), sankey_chart),
                ("Chord · group flows".to_string(), chord_chart),
                ("Network · force graph".to_string(), network_chart),
                ("Line3D · helix scene".to_string(), line3d_chart),
                ("Scatter3D · point cloud scene".to_string(), scatter3d_chart),
            ],
        }
    }
}

#[cfg(feature = "viz")]
fn chart_hint(model: &chart_px::ChartModel) -> &'static str {
    use chart_px::ChartModel;
    match model {
        ChartModel::Mesh(_) | ChartModel::Surface3D(_) | ChartModel::Plot3D(_) => {
            "drag to orbit · wheel to zoom · pinch to zoom"
        }
        ChartModel::DualAxis(_) => {
            "click series or axis to activate y · drag box zoom · middle-drag pan · wheel zoom · Ctrl+drag axis zoom"
        }
        ChartModel::Pie(_)
        | ChartModel::Treemap(_)
        | ChartModel::Polar(_)
        | ChartModel::Sunburst(_)
        | ChartModel::Icicle(_)
        | ChartModel::Pack(_)
        | ChartModel::Tree(_)
        | ChartModel::Voronoi(_)
        | ChartModel::Sankey(_)
        | ChartModel::Chord(_)
        | ChartModel::Network(_) => "hover for details",
        _ => "drag box zoom · middle-drag pan · wheel zoom · Ctrl+drag axis zoom · right-click menu",
    }
}

#[cfg(feature = "viz")]
impl Render for Charts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let hint_color = muted(&style);
        let mut pane = scroll_pane_bar("charts-scroll", &style, lw::ScrollbarVisibility::Always);
        for (title, view) in &self.charts {
            let hint = chart_hint(view.read(cx).model());
            pane = pane.child(
                framed(&style)
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .p(px(8.))
                    .h(px(230.))
                    .flex_none()
                    .child(SharedString::from(title.clone()))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(hint_color)
                            .child(hint),
                    )
                    .child(div().flex_1().min_h_0().child(view.clone())),
            );
        }
        pane
    }
}

// ---------------------------------------------------------------------------
// The workbench
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Preset {
    Flagship,
    Minimal,
    Stock,
}

impl Preset {
    const ALL: [Preset; 3] = [Preset::Flagship, Preset::Minimal, Preset::Stock];

    fn style(self, cx: &App) -> DockGeometryStyle {
        let theme = cx.theme();
        match self {
            Preset::Flagship => DockGeometryStyle::new()
                .gap(px(7.))
                .gap_outer(px(6.))
                // The theme's card radius (Lace's `corner_radius`).
                .panel_radius(theme.radius_lg)
                .outline(OutlineStyle::themed(px(1.)))
                .splitter(|s| flagship_splitter(s, 1.10, cx)),
            // Square panels, the same splitter handle as Flagship.
            Preset::Minimal => DockGeometryStyle::new()
                .gap(px(4.))
                .panel_radius(px(0.))
                .splitter(|s| flagship_splitter(s, 1.33, cx)),
            Preset::Stock => DockGeometryStyle::default(),
        }
    }
}

struct Workbench {
    sidebars: Entity<Sidebars>,
    /// The dock the sidebars wrap, kept for the layout save and load.
    area: Entity<DockArea>,
    floating: Entity<FloatingLayer>,
    skin: Rc<GeometryDockSkin>,
    preset: Preset,
    theme: usize,
    /// The last thing a layout or theme button did, good or bad.
    status: SharedString,
}

/// Exercise real tab and splitter hitboxes. The cross's left cell is inside
/// the normal centre drop zone on a wide pane, so the resulting split also
/// checks that the cell itself received the drop.
async fn workbench_band_drags(
    workbench: &WeakEntity<Workbench>,
    cx: &mut AsyncWindowContext,
) -> bool {
    let settle = std::time::Duration::from_millis(150);
    cx.background_executor().timer(settle).await;
    let Ok(Some((overview, problems, from, to))) = workbench.update_in(cx, |workbench, _, cx| {
        let rails = workbench.sidebars.read(cx);
        let overview = rails.keyed_panel("overview")?;
        let problems = rails.keyed_panel("problems")?;
        let top = rails.band_pane_bounds(BandEdge::Top, overview, cx)?;
        let bottom = rails.band_pane_bounds(BandEdge::Bottom, problems, cx)?;
        let strip = lace_gpui::edge_tabs::TabEdgeStyle::current(cx).height;
        let from = point(top.left() + px(42.), top.top() + strip * 0.5);
        let to = bottom.center() + point(px(-34.), strip * 0.5);
        Some((overview, problems, from, to))
    }) else {
        return false;
    };
    if !workbench_drag(cx, from, to).await {
        return false;
    }
    cx.background_executor().timer(settle).await;
    let Ok(Some((split, from, to, previous_height))) = workbench.update_in(cx, |workbench, _, cx| {
        let rails = workbench.sidebars.read(cx);
        let bottom = rails.band_area(BandEdge::Bottom)?.read(cx);
        let overview = DockSpot::of(bottom, overview)?;
        let problems = DockSpot::of(bottom, problems)?;
        let saved = rails.save_bands(cx);
        let split = saved.top.is_none()
            && overview.path.first() == Some(&0)
            && problems.path.first() == Some(&1);
        let bounds = bottom.bounds();
        let y = bounds.top() - workbench.skin.style().gap.width * 0.5;
        let from = point(bounds.center().x, y);
        Some((split, from, from - point(px(0.), px(36.)), saved.bottom?.height))
    }) else {
        println!("band-to-band cross: no destination split");
        return false;
    };
    if !workbench_drag(cx, from, to).await {
        println!("band splitter: drag did not start");
        return false;
    }
    cx.background_executor().timer(settle).await;
    let Ok(Some((resized, from, to))) = workbench.update_in(cx, |workbench, _, cx| {
        let rails = workbench.sidebars.read(cx);
        let bounds = rails.band_pane_bounds(BandEdge::Bottom, overview, cx)?;
        let resized = rails.save_bands(cx).bottom?.height > previous_height + px(20.);
        let main = workbench.area.read(cx).bounds();
        let strip = lace_gpui::edge_tabs::TabEdgeStyle::current(cx).height;
        let from = point(bounds.left() + px(42.), bounds.top() + strip * 0.5);
        let to = point(main.center().x, main.top() + main.size.height * 0.25);
        Some((resized, from, to))
    }) else {
        return false;
    };
    let moved = workbench_drag(cx, from, to).await
        && workbench.update_in(cx, |workbench, _, cx| {
            workbench.area.read(cx).panel(overview).is_some()
                && workbench.sidebars.read(cx).band_area(BandEdge::Bottom)
                    .is_some_and(|area| area.read(cx).panel(overview).is_none())
        }).unwrap_or(false);
    cx.background_executor().timer(settle).await;
    let Ok(Some((from, to))) = workbench.update_in(cx, |workbench, _, cx| {
        let main = workbench.area.read(cx).bounds();
        let rails = workbench.sidebars.read(cx);
        let bottom = rails.band_pane_bounds(BandEdge::Bottom, problems, cx)?;
        let strip = lace_gpui::edge_tabs::TabEdgeStyle::current(cx).height;
        let from = point(bottom.left() + px(42.), bottom.top() + strip * 0.5);
        let to = point(main.center().x, main.top() + px(25.));
        Some((from, to))
    }) else {
        return false;
    };
    let edge_drop = workbench_drag(cx, from, to).await
        && workbench.update_in(cx, |workbench, _, cx| {
            let rails = workbench.sidebars.read(cx);
            rails.band_area(BandEdge::Top)
                .is_some_and(|area| area.read(cx).panel(problems).is_some())
                && rails.save_bands(cx).bottom.is_none()
        }).unwrap_or(false);
    println!(
        "band-to-band cross: {split}, band resize: {resized}, band-to-dock drag: {moved}, window edge: {edge_drop}"
    );
    split && resized && moved && edge_drop
}

async fn workbench_drag(
    cx: &mut AsyncWindowContext,
    from: Point<Pixels>,
    to: Point<Pixels>,
) -> bool {
    fn move_to(window: &mut Window, cx: &mut App, position: Point<Pixels>, pressed: bool) {
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent {
            position,
            modifiers: Modifiers::default(),
            pressed_button: pressed.then_some(MouseButton::Left),
        }), cx);
    }
    let active = cx.update(|window, cx| {
        move_to(window, cx, from, false);
        window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
            position: from,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }), cx);
        move_to(window, cx, from + point(px(10.), px(0.)), true);
        move_to(window, cx, to, true);
        cx.has_active_drag()
    }).unwrap_or(false);
    let settle = std::time::Duration::from_millis(100);
    cx.background_executor().timer(settle).await;
    _ = cx.update(|window, cx| move_to(window, cx, to, true));
    cx.background_executor().timer(settle).await;
    _ = cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
            position: to,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
        }), cx);
    });
    active
}

fn panel_view<P: Panel>(panel: Entity<P>) -> Arc<dyn BasePanelView> {
    // Lets Lace take a registry-built panel out of the dock after a load,
    // which is what `Sidebars::adopt` and `FloatingLayer::adopt` need.
    lace_gpui::restore::track(&panel);
    Arc::new(PanelHandle::new(panel))
}

impl Workbench {
    fn new(theme: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let preset = Preset::Flagship;
        let (area, skin) = GeometryDockSkin::dock_area("lace-workbench", None, preset.style(cx), window, cx);
        skin.set_close_button_visible(true, cx);

        let explorer = cx.new(|cx| Explorer::new(window, cx));
        let search = cx.new(|cx| Search::new(window, cx));
        let editor = cx.new(|cx| Editor::new(window, cx));
        let controls = cx.new(|cx| Controls::new(window, cx));
        let data = cx.new(|cx| Data::new(window, cx));
        let layout = cx.new(Layout::new);
        let overview = cx.new(Overview::new);
        let properties = cx.new(|cx| Properties::new(window, cx));
        let appearance = cx.new(|cx| Appearance::new(skin.clone(), cx));
        let navigation = cx.new(Navigation::new);
        let console = cx.new(|cx| Console::new(window, cx));
        let problems = cx.new(Problems::new);
        let mixer = cx.new(Mixer::new);
        #[cfg(feature = "viz")]
        let view3d = cx.new(View3d::new);
        #[cfg(feature = "viz")]
        let graphs = cx.new(Graphs::new);
        #[cfg(feature = "viz")]
        let charts = cx.new(Charts::new);

        let left = DockLayout::tabs()
            .panel_view(panel_view(explorer.clone()), cx)
            .panel_view(panel_view(search.clone()), cx)
            .active_index(0);
        let workbench = DockLayout::tabs()
            .panel_view(panel_view(editor.clone()), cx)
            .panel_view(panel_view(controls.clone()), cx)
            .panel_view(panel_view(data.clone()), cx)
            .panel_view(panel_view(layout.clone()), cx)
            .active_index(1);
        let side = DockLayout::tabs().panel_view(panel_view(overview.clone()), cx).active_index(0);
        #[cfg(feature = "viz")]
        let viz = DockLayout::tabs()
            .panel_view(panel_view(view3d.clone()), cx)
            .panel_view(panel_view(graphs.clone()), cx)
            .panel_view(panel_view(charts.clone()), cx)
            .active_index(2);
        #[cfg(feature = "viz")]
        let center = DockLayout::h_split()
            .child(workbench, None)
            .child(viz, Some(px(360.)))
            .child(side, Some(px(280.)));
        #[cfg(not(feature = "viz"))]
        let center = DockLayout::h_split().child(workbench, None).child(side, Some(px(280.)));
        let right = DockLayout::tabs()
            .panel_view(panel_view(properties.clone()), cx)
            .panel_view(panel_view(appearance.clone()), cx)
            .panel_view(panel_view(navigation.clone()), cx)
            .active_index(0);
        let bottom = DockLayout::tabs()
            .panel_view(panel_view(console.clone()), cx)
            .panel_view(panel_view(problems.clone()), cx)
            .panel_view(panel_view(mixer.clone()), cx)
            .active_index(0);

        area.update(cx, |area, cx| {
            area.set_center(center, window, cx);
            area.set_dock(DockPlacement::Left, left, window, cx);
            area.set_dock_size(DockPlacement::Left, px(270.), window, cx);
            area.set_dock(DockPlacement::Right, right, window, cx);
            area.set_dock_size(DockPlacement::Right, px(300.), window, cx);
            area.set_dock(DockPlacement::Bottom, bottom, window, cx);
            area.set_dock_size(DockPlacement::Bottom, px(220.), window, cx);
        });

        // Panels are named for the layout file by key, and every pin-able
        // panel gets one: a PanelId does not survive the process, a key does.
        let keyed: [(&str, PanelId); 13] = [
            ("explorer", PanelId::from(explorer.entity_id())),
            ("search", PanelId::from(search.entity_id())),
            ("editor", PanelId::from(editor.entity_id())),
            ("controls", PanelId::from(controls.entity_id())),
            ("data", PanelId::from(data.entity_id())),
            ("layout", PanelId::from(layout.entity_id())),
            ("overview", PanelId::from(overview.entity_id())),
            ("properties", PanelId::from(properties.entity_id())),
            ("appearance", PanelId::from(appearance.entity_id())),
            ("navigation", PanelId::from(navigation.entity_id())),
            ("console", PanelId::from(console.entity_id())),
            ("problems", PanelId::from(problems.entity_id())),
            ("mixer", PanelId::from(mixer.entity_id())),
        ];
        #[cfg_attr(not(feature = "viz"), allow(unused_mut))]
        let mut keyed: Vec<(&str, PanelId)> = keyed.to_vec();
        #[cfg(feature = "viz")]
        keyed.extend([
            ("view3d", PanelId::from(view3d.entity_id())),
            ("graphs", PanelId::from(graphs.entity_id())),
            ("charts", PanelId::from(charts.entity_id())),
        ]);
        let keyed = Rc::new(keyed);
        let pinned = [PanelId::from(navigation.entity_id()), PanelId::from(mixer.entity_id())];
        let for_sidebars = keyed.clone();
        let sidebars = cx.new(|cx| {
            let mut s = Sidebars::new(area.clone(), &skin, cx);
            for (key, id) in for_sidebars.iter() {
                s.key(*id, *key);
            }
            s.pinnable(&explorer, Some(lucide(Explorer::ICON)));
            s.pinnable(&search, Some(lucide(Search::ICON)));
            s.pinnable(&editor, Some(lucide(Editor::ICON)));
            s.pinnable(&controls, Some(lucide(Controls::ICON)));
            s.pinnable(&data, Some(lucide(Data::ICON)));
            s.pinnable(&layout, Some(lucide(Layout::ICON)));
            s.pinnable(&overview, Some(lucide(Overview::ICON)));
            s.pinnable(&properties, Some(lucide(Properties::ICON)));
            s.pinnable(&appearance, Some(lucide(Appearance::ICON)));
            s.pinnable(&navigation, Some(lucide(Navigation::ICON)));
            s.pinnable(&console, Some(lucide(Console::ICON)));
            s.pinnable(&problems, Some(lucide(Problems::ICON)));
            s.pinnable(&mixer, Some(lucide(Mixer::ICON)));
            s
        });
        sidebars.update(cx, |s, cx| {
            for id in pinned {
                s.pin(id, None, window, cx);
            }
        });

        // Any pane can be floated out; the demo offers the two that show a
        // pane with real content best.
        let floating = cx.new(|_| {
            let mut layer = FloatingLayer::new(area.clone()).with_sidebars(sidebars.clone());
            layer.floatable(&data, "data");
            layer.floatable(&overview, "overview");
            layer.floatable(&console, "console");
            layer
        });

        // A saved layout names panels by their registry name, so every pane
        // type needs a builder: this is what lets a load bring back a real
        // panel instead of a placeholder.
        register_panels(skin.clone(), cx);

        let workbench = Self {
            sidebars,
            area,
            floating,
            skin,
            preset,
            theme,
            status: SharedString::from("Save layout, load it again, or load a theme JSON"),
        };
        if std::env::args().any(|arg| arg == "--selfcheck") {
            // The demo's own smoke test, on the real window: save, load and
            // save again, then check the file kept what it should.
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(600))
                    .await;
                let Ok((navigation, bottom, top)) = this.update_in(cx, |workbench, window, cx| {
                    let rails = workbench.sidebars.read(cx);
                    let navigation = rails.keyed_panel("navigation").expect("Navigation starts pinned");
                    let bottom = rails.keyed_panel("problems").expect("Problems starts docked");
                    let top = rails.keyed_panel("overview").expect("Overview starts docked");
                    workbench.sidebars.update(cx, |rails, cx| {
                        // Remove the right rail for the width check. The
                        // bottom rail sits below the full-width workspace.
                        rails.unpin(navigation, window, cx);
                        rails.dock_edge(bottom, gpui_kit::base::Placement::Bottom, window, cx);
                        rails.dock_edge(top, gpui_kit::base::Placement::Top, window, cx);
                    });
                    (navigation, bottom, top)
                }) else {
                    std::process::exit(1);
                };
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let report = this.update_in(cx, |workbench, window, cx| {
                    let outer = workbench.skin.style().gap.outer;
                    let width = window.viewport_size().width;
                    let rails = workbench.sidebars.read(cx);
                    let main = workbench.area.read(cx).bounds();
                    let mut bands = Vec::new();
                    for (edge, id) in [(BandEdge::Bottom, bottom), (BandEdge::Top, top)] {
                        let bounds = rails.band_pane_bounds(edge, id, cx);
                        let fits = bounds.is_some_and(|bounds| {
                            (f32::from(bounds.left() - outer)).abs() <= 1.
                                && (f32::from(bounds.right() - (width - outer))).abs() <= 1.
                                && match edge {
                                    BandEdge::Top => bounds.bottom() <= main.top(),
                                    BandEdge::Bottom => bounds.top() >= main.bottom(),
                                }
                        });
                        bands.push((edge, bounds, fits));
                    }
                    workbench.sidebars.update(cx, |rails, cx| rails.pin(navigation, None, window, cx));
                    workbench.float_panel("data", window, cx);
                    workbench.save_layout(cx);
                    let saved = workbench.status.to_string();
                    // Clear the bands first so load has to rebuild both panes.
                    workbench.sidebars.update(cx, |rails, cx| {
                        rails.load_bands(DockBandsState::default(), window, cx);
                    });
                    workbench.load_layout(window, cx);
                    let loaded = workbench.status.to_string();
                    let rails = workbench.sidebars.read(cx);
                    let restored_bands = [(BandEdge::Bottom, "problems"), (BandEdge::Top, "overview")]
                        .map(|(edge, key)| {
                            let restored = rails.keyed_panel(key).is_some_and(|id| {
                                rails.band_area(edge).is_some_and(|area| area.read(cx).panel(id).is_some())
                                    && workbench.area.read(cx).panel(id).is_none()
                            });
                            (edge, restored)
                        });
                    workbench.save_layout(cx);
                    let resaved = workbench.status.to_string();
                    let band_pinning = workbench.sidebars.update(cx, |rails, cx| {
                        let id = rails.keyed_panel("problems").expect("Problems was rebuilt");
                        rails.pin(id, None, window, cx);
                        let was_pinned = rails.is_pinned(id) && rails.save_bands(cx).bottom.is_none();
                        rails.unpin(id, window, cx);
                        was_pinned && rails.band_area(BandEdge::Bottom)
                            .is_some_and(|area| area.read(cx).panel(id).is_some())
                    });
                    let overview = workbench.floating.read(cx).panel("overview").expect("Overview was adopted");
                    workbench.float_panel("overview", window, cx);
                    let band_floating = workbench.sidebars.read(cx).save_bands(cx).top.is_none()
                        && workbench.floating.update(cx, |layer, cx| layer.dock("overview", window, cx))
                        && workbench.sidebars.read(cx).band_area(BandEdge::Top)
                            .is_some_and(|area| area.read(cx).panel(overview).is_some());
                    let band_homes = [("band pin and unpin".into(), band_pinning), ("band float and dock".into(), band_floating)];
                    // Across the restart, panes go back where they were:
                    // unpin and dock each, and compare with the saved spot.
                    let mut homes = Vec::from(band_homes);
                    let rails_state = workbench.sidebars.read(cx).save(cx);
                    let pinned: Vec<(String, PanelId)> = workbench
                        .sidebars
                        .read(cx)
                        .pinned_keys()
                        .map(|(key, id)| (key.to_owned(), id))
                        .collect();
                    for (key, id) in pinned {
                        let origin = rails_state.get(&key).map(|e| e.origin.clone());
                        workbench.sidebars.update(cx, |rails, cx| rails.unpin(id, window, cx));
                        let now = DockSpot::of(workbench.area.read(cx), id);
                        let home = origin.is_some_and(|o| {
                            now.as_ref().is_some_and(|n| n.placement == o.placement && n.path == o.path)
                        });
                        homes.push((key, home));
                    }
                    let floats = workbench.floating.read(cx).save();
                    for entry in floats.entries {
                        let Some(want) = entry.home.clone() else { continue };
                        let id = workbench.floating.read(cx).panel(&entry.key);
                        workbench.floating.update(cx, |layer, cx| layer.dock(&entry.key, window, cx));
                        let now = id.and_then(|id| DockSpot::of(workbench.area.read(cx), id));
                        let home = now.is_some_and(|n| n.placement == want.placement && n.path == want.path);
                        homes.push((entry.key.clone(), home));
                    }
                    // A dock-restored pane can be pinned again.
                    let explorer = workbench
                        .sidebars
                        .read(cx)
                        .keyed_panel("explorer");
                    let repinned = explorer.is_some_and(|id| {
                        workbench.sidebars.update(cx, |rails, cx| {
                            rails.pin(id, None, window, cx);
                            rails.is_pinned(id)
                        })
                    });
                    homes.push(("explorer re-pinned".into(), repinned));
                    // The theme file path too: import it with overrides on
                    // top and repaint both widget layers from the result.
                    workbench.load_theme_json(window, cx);
                    let theme = workbench.status.to_string();
                    let rails: Vec<String> = workbench
                        .sidebars
                        .read(cx)
                        .missing()
                        .iter()
                        .map(|entry| entry.key.clone())
                        .collect();
                    let file = std::fs::read_to_string(layout_path()).unwrap_or_default();
                    (saved, loaded, resaved, theme, rails, file, homes, bands, restored_bands)
                });
                let Ok((saved, loaded, resaved, theme, rails, file, homes, bands, restored_bands)) = report else {
                    std::process::exit(1);
                };
                println!("save:  {saved}");
                println!("load:  {loaded}");
                println!("save:  {resaved}");
                println!("theme: {theme}");
                println!("home:  {homes:?}");
                println!("band bounds: {bands:?}");
                println!("bands restored: {restored_bands:?}");
                let bands_ok = bands.iter().all(|(_, _, fits)| *fits)
                    && restored_bands.iter().all(|(_, restored)| *restored);
                let homes_ok = !homes.is_empty() && homes.iter().all(|(_, home)| *home);
                let theme_ok = !theme.contains("failed");
                let dock_kept = file.contains(MISSING_PANEL);
                let rail_kept = file.contains(MISSING_RAIL);
                let rail_missing = rails.iter().any(|key| key == "ext.notebook");
                println!(
                    "kept: dock placeholder {dock_kept}, rail entry {rail_kept}, \
                     rail placeholder {rail_missing}, rails {rails:?}"
                );
                let interactions_ok = workbench_band_drags(&this, cx).await;
                if dock_kept && rail_kept && rail_missing && theme_ok && homes_ok && bands_ok
                    && interactions_ok
                {
                    println!("selfcheck: ok");
                    cx.update(|_, cx| cx.quit()).ok();
                } else {
                    println!("selfcheck: FAILED");
                    std::process::exit(1);
                }
            })
            .detach();
        }
        workbench
    }

    /// Lift a pane out of the dock and place it over the workbench.
    fn float_panel(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let placed = self.floating.update(cx, |layer, cx| {
            layer.float(
                key,
                point(px(320.), px(160.)),
                size(px(420.), px(320.)),
                window,
                cx,
            )
        });
        self.status = if placed {
            format!("Floating {key}").into()
        } else {
            format!("{key} is not floatable").into()
        };
        cx.notify();
    }

    /// Write the layout to the temp directory: the dock, the pinned panels
    /// and the floating panes, plus one panel no host can provide so the
    /// placeholder path is exercised.
    fn save_layout(&mut self, cx: &mut App) {
        let dock = with_missing_panel(self.area.read(cx).dump(cx));
        let mut sidebars = self.sidebars.read(cx).save(cx);
        // ...and one sidebar entry for an extension that is not installed. A
        // restored layout already carries it, so only a fresh one gets it.
        if !sidebars.entries.iter().any(|entry| entry.key == MISSING_RAIL) {
            sidebars
                .entries
                .push(SidebarEntry::new(MISSING_RAIL, SideEdge::Right));
        }
        let floating = self.floating.read(cx).save();
        let bands = self.sidebars.read(cx).save_bands(cx);
        let file = serde_json::json!({
            "version": 1,
            "dock": dock,
            "bands": bands,
            "sidebars": sidebars,
            "floating": floating,
        });
        let path = layout_path();
        self.status = match std::fs::write(
            &path,
            serde_json::to_string_pretty(&file).unwrap_or_default(),
        ) {
            Ok(()) => format!(
                "Saved {} pinned, {} floating, 1 missing panel to {}",
                sidebars.entries.len(),
                floating.entries.len(),
                path.display()
            )
            .into(),
            Err(e) => format!("Save failed: {e}").into(),
        };
    }

    /// Read that file back: the dock through the kit's `load`, the pinned
    /// panels and the floating panes through Lace's own states.
    fn load_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = layout_path();
        let value: serde_json::Value =
            match std::fs::read_to_string(&path).and_then(|text| {
                serde_json::from_str(&text).map_err(|e| std::io::Error::other(e.to_string()))
            }) {
                Ok(value) => value,
                Err(e) => {
                    self.status = format!("No layout loaded: {e}").into();
                    return;
                }
            };
        let dock: DockAreaState = match serde_json::from_value(value["dock"].clone()) {
            Ok(dock) => dock,
            Err(e) => {
                self.status = format!("Layout has no dock state: {e}").into();
                return;
            }
        };
        let sidebars: SidebarsState =
            serde_json::from_value(value["sidebars"].clone()).unwrap_or_default();
        let floating: FloatingPanesState =
            serde_json::from_value(value["floating"].clone()).unwrap_or_default();

        let bands: DockBandsState =
            match value.get("bands").cloned().map(serde_json::from_value).transpose() {
                Ok(bands) => bands.unwrap_or_default(),
                Err(e) => {
                    self.status = format!("Invalid dock bands: {e}").into();
                    return;
                }
            };
        // A load replaces the workspace. Return live pinned and floating
        // panes to the old layout first so they cannot shadow rebuilt panes.
        let pinned: Vec<_> = self.sidebars.read(cx).pinned_keys().map(|(_, id)| id).collect();
        self.sidebars.update(cx, |rails, cx| {
            for id in pinned {
                rails.unpin(id, window, cx);
            }
        });
        let floating_keys: Vec<_> = self.floating.read(cx).keys().map(str::to_owned).collect();
        self.floating.update(cx, |layer, cx| {
            for key in floating_keys {
                layer.dock(&key, window, cx);
            }
        });
        self.area.update(cx, |area, cx| {
            area.load(dock, window, cx).ok();
        });
        self.sidebars.update(cx, |sidebars, cx| sidebars.load_bands(bands, window, cx));
        // The load rebuilt every docked pane as a new entity: offer those
        // for pinning and floating again, by the key their name maps to.
        let adopted = self.sidebars.update(cx, |rails, cx| {
            rails.adopt(cx, |name, _| {
                let key = panel_key(name)?;
                Some((key.into(), key_icon(key)))
            })
        });
        self.floating.update(cx, |layer, cx| {
            layer.adopt(cx, |name, _| {
                panel_key(name)
                    .filter(|key| matches!(*key, "data" | "overview" | "console"))
                    .map(str::to_owned)
            })
        });
        let skin = self.skin.clone();
        let mut resolve = move |key: &str, window: &mut Window, cx: &mut App| {
            rebuild(key, &skin, window, cx)
        };
        let pinned = self.sidebars.update(cx, |rails, cx| {
            rails.restore(&sidebars, &mut resolve, window, cx)
        });
        let floated =
            self.floating
                .update(cx, |layer, cx| layer.restore(&floating, &mut resolve, window, cx));
        self.status = format!(
            "Loaded: {} pinned, {} floating, {} re-adopted, missing [{}]",
            pinned.restored.len(),
            floated.restored.len(),
            adopted,
            pinned
                .missing
                .iter()
                .chain(floated.missing.iter())
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        )
        .into();
        cx.notify();
    }

    /// Load a theme file from the temp directory with a set of role
    /// overrides on top. The first press writes a sample file built from the
    /// current preset.
    fn load_theme_json(&mut self, window: &mut Window, cx: &mut App) {
        let path = std::env::temp_dir().join("lace_theme.json");
        let json = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            let sample = skin::theme_json(THEMES[self.theme]);
            let _ = std::fs::write(&path, &sample);
            sample
        });
        let overrides = match ThemeOverrides::parse(
            r##"{"accent": "#ff9a00", "border": "#3a3a3a", "tab_bar": "#12141c"}"##,
        ) {
            Ok(overrides) => overrides,
            Err(e) => {
                self.status = format!("Override file failed: {e}").into();
                return;
            }
        };
        match skin::apply_theme_json(&json, Some(&overrides), cx) {
            Ok(published) => {
                // The widget palette is built from the same spec and tokens,
                // so lace-widgets follows an imported theme too.
                lace_widgets::install(
                    lace_widgets::style::LaceStyle::new(&published.spec, &published.tokens),
                    cx,
                );
                sync_pill_style(cx);
                self.skin.set_style(self.preset.style(cx), cx);
                let corrected = published.report.corrected();
                self.status = format!(
                    "{}: {} override(s), {} corrected{}",
                    published.spec.name,
                    published.report.applied.len(),
                    corrected.len(),
                    if published.report.problems.is_empty() {
                        String::new()
                    } else {
                        format!(
                            ", problems: {}",
                            published
                                .report
                                .problems
                                .iter()
                                .map(|problem| problem.to_string())
                                .collect::<Vec<_>>()
                                .join("; ")
                        )
                    }
                )
                .into();
                window.refresh();
            }
            Err(e) => self.status = format!("Theme JSON failed: {e}").into(),
        }
    }

    fn set_theme(&mut self, ix: usize, window: &mut Window, cx: &mut App) {
        self.theme = ix % THEMES.len();
        let name = THEMES[self.theme].name;
        skin::apply(name, cx);
        lace_widgets::install_preset(name, cx);
        sync_pill_style(cx);
        // Explicit splitter colours are captured when the style is built.
        self.skin.set_style(self.preset.style(cx), cx);
        window.refresh();
    }

    fn set_preset(&mut self, preset: Preset, cx: &mut App) {
        self.preset = preset;
        self.skin.set_style(preset.style(cx), cx);
        // The sidebar panel reads the new style on its next render.
        self.sidebars.update(cx, |_, cx| cx.notify());
    }
}

impl Render for Workbench {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let pal = *style.pal(State::NORMAL);
        let w = cx.entity().downgrade();
        let theme = self.theme;
        let preset = Preset::ALL.iter().position(|p| *p == self.preset).unwrap_or(0);
        let mode = self.sidebars.read(cx).focus_behavior();
        let status = self.status.clone();
        let focus = SidebarFocus::ALL.iter().position(|m| *m == mode).unwrap_or(0);

        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .h(px(40.))
            .child(lw::MenuBarItem::new("mb-file", "File"))
            .child(lw::MenuBarItem::new("mb-edit", "Edit"))
            .child(lw::MenuBarItem::new("mb-view", "View"))
            .child(lw::MenuBarItem::new("mb-window", "Window"))
            .child(div().w(px(16.)))
            .child(
                lw::ToolButton::new("wb-prev", "<")
                    .auto_raise()
                    .on_click(tap(&w, move |b: &mut Workbench, window, cx| b.set_theme(theme + THEMES.len() - 1, window, cx))),
            )
            .child(
                div().w(px(170.)).child(
                    lw::ComboBox::new("wb-theme", THEMES.iter().map(|t| t.name))
                        .selected(Some(theme))
                        .on_select(on(&w, |b: &mut Workbench, i: usize, window, cx| b.set_theme(i, window, cx))),
                ),
            )
            .child(
                lw::ToolButton::new("wb-next", ">")
                    .auto_raise()
                    .on_click(tap(&w, move |b: &mut Workbench, window, cx| b.set_theme(theme + 1, window, cx))),
            )
            .child(div().w(px(16.)))
            .child(
                lw::Segmented::new("wb-preset", ["Flagship", "Minimal", "Stock"])
                    .selected(Some(preset))
                    .on_select(on(&w, |b: &mut Workbench, i: usize, _, cx| b.set_preset(Preset::ALL[i], cx))),
            )
            .child(div().w(px(16.)))
            .child(
                div().w(px(190.)).child(
                    lw::ComboBox::new("wb-sidebar-focus", SidebarFocus::ALL.iter().map(|m| m.label()))
                        .selected(Some(focus))
                        .on_select(on(&w, |b: &mut Workbench, i: usize, _, cx| {
                            b.sidebars.update(cx, |s, cx| s.set_focus_behavior(SidebarFocus::ALL[i], cx));
                        })),
                ),
            )
            .child(
                lw::Switch::new("wb-modern-look")
                    .label("Modern look")
                    .checked(skin::modern_look(cx))
                    .on_change(on(&w, |b: &mut Workbench, enabled, _, cx| {
                        skin::set_modern_look(enabled, cx);
                        b.skin.set_style(b.preset.style(cx), cx);
                        lace_widgets::style::sync_kit_scrollbar(cx);
                    })),
            )
            .child(
                lw::Switch::new("wb-pill-tabs")
                    .label("Pill tabs")
                    .checked(skin::pill_tabs(cx))
                    .on_change(on(&w, |b: &mut Workbench, enabled, _, cx| {
                        apply_pill_tabs(enabled, cx);
                        b.skin.set_style(b.preset.style(cx), cx);
                    })),
            )
            .child(div().w(px(16.)))
            .child(
                lw::ToolButton::new("wb-save-layout", "Save layout")
                    .auto_raise()
                    .on_click(tap(&w, |b: &mut Workbench, _, cx| b.save_layout(cx))),
            )
            .child(
                lw::ToolButton::new("wb-load-layout", "Load layout")
                    .auto_raise()
                    .on_click(tap(&w, |b: &mut Workbench, window, cx| b.load_layout(window, cx))),
            )
            .child(
                lw::ToolButton::new("wb-float", "Float Data")
                    .auto_raise()
                    .on_click(tap(&w, |b: &mut Workbench, window, cx| {
                        b.float_panel("data", window, cx)
                    })),
            )
            .child(
                lw::ToolButton::new("wb-theme-json", "Theme JSON")
                    .auto_raise()
                    .on_click(tap(&w, |b: &mut Workbench, window, cx| {
                        b.load_theme_json(window, cx)
                    })),
            )
            .child(div().flex_1())
            .child(
                div()
                    .max_w(px(560.))
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(style.small_font_size))
                    .text_color(muted(&style))
                    .child(status),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(hsla(pal.window))
            .text_color(hsla(pal.window_text))
            .text_size(px(style.font_size))
            .font_family("Segoe UI")
            .child(bar)
            // The floating panes are placed in this container's coordinates,
            // so it has to be the positioned ancestor of both.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.sidebars.clone())
                    .child(self.floating.clone()),
            )
    }
}

/// Where the demo keeps its layout between two runs.
fn layout_path() -> std::path::PathBuf {
    std::env::temp_dir().join("lace_workbench_layout.json")
}

/// Give the saved dock one panel no host can provide: the "extension was
/// uninstalled" case, which the placeholder has to survive a load and a save.
fn with_missing_panel(mut dock: DockAreaState) -> DockAreaState {
    fn first_tabs(state: &mut PanelState) -> Option<&mut PanelState> {
        if matches!(state.info, PanelInfo::Tabs { .. }) {
            return Some(state);
        }
        state.children.iter_mut().find_map(first_tabs)
    }
    fn holds(state: &PanelState, name: &str) -> bool {
        state.panel_name == name || state.children.iter().any(|child| holds(child, name))
    }
    // A loaded layout already carries the entry, and the placeholder keeps it
    // under its original name: only a fresh layout gets one added.
    if holds(&dock.center, MISSING_PANEL) {
        return dock;
    }
    if let Some(tabs) = first_tabs(&mut dock.center) {
        tabs.children.push(PanelState::new(MISSING_PANEL));
    }
    dock
}

/// The demo's deliberately unavailable panel and rail entry: the
/// "extension was uninstalled" case.
const MISSING_PANEL: &str = "Uninstalled Notes";
const MISSING_RAIL: &str = "ext.notebook";

/// A fresh view of the panel `key` names, or `None` for a key this build has
/// no panel for. The one table both the saves and the registry read.
fn rebuild(
    key: &str,
    skin: &Rc<GeometryDockSkin>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<dyn BasePanelView>> {
    let view = match key {
        "explorer" => panel_view(cx.new(|cx| Explorer::new(window, cx))),
        "search" => panel_view(cx.new(|cx| Search::new(window, cx))),
        "editor" => panel_view(cx.new(|cx| Editor::new(window, cx))),
        "controls" => panel_view(cx.new(|cx| Controls::new(window, cx))),
        "data" => panel_view(cx.new(|cx| Data::new(window, cx))),
        "layout" => panel_view(cx.new(Layout::new)),
        "overview" => panel_view(cx.new(Overview::new)),
        "properties" => panel_view(cx.new(|cx| Properties::new(window, cx))),
        "appearance" => {
            let skin = skin.clone();
            panel_view(cx.new(|cx| Appearance::new(skin, cx)))
        }
        "navigation" => panel_view(cx.new(Navigation::new)),
        "console" => panel_view(cx.new(|cx| Console::new(window, cx))),
        "problems" => panel_view(cx.new(Problems::new)),
        "mixer" => panel_view(cx.new(Mixer::new)),
        #[cfg(feature = "viz")]
        "view3d" => panel_view(cx.new(View3d::new)),
        #[cfg(feature = "viz")]
        "graphs" => panel_view(cx.new(Graphs::new)),
        #[cfg(feature = "viz")]
        "charts" => panel_view(cx.new(Charts::new)),
        _ => return None,
    };
    Some(view)
}

/// Register a builder per pane type, so `DockArea::load` can rebuild the
/// panels a saved layout names. A name with no builder becomes Lace's
/// placeholder instead, which is the point: the entry is kept.
fn register_panels(skin: Rc<GeometryDockSkin>, cx: &mut App) {
    for (key, name) in panels() {
        let skin = skin.clone();
        register_panel(cx, name, move |_, window, cx| {
            rebuild(key, &skin, window, cx).unwrap_or_else(|| {
                panel_view(cx.new(|cx| {
                    lace_gpui::placeholder::MissingPanel::for_key(name, cx)
                }))
            })
        });
    }
}

/// The host key for a registry panel name.
fn panel_key(name: &str) -> Option<&'static str> {
    panels()
        .into_iter()
        .find(|(_, panel)| *panel == name)
        .map(|(key, _)| key)
}

/// The rail icon for a key.
fn key_icon(key: &str) -> Option<Icon> {
    Some(lucide(match key {
        "explorer" => Explorer::ICON,
        "search" => Search::ICON,
        "editor" => Editor::ICON,
        "controls" => Controls::ICON,
        "data" => Data::ICON,
        "layout" => Layout::ICON,
        "overview" => Overview::ICON,
        "properties" => Properties::ICON,
        "appearance" => Appearance::ICON,
        "navigation" => Navigation::ICON,
        "console" => Console::ICON,
        "problems" => Problems::ICON,
        "mixer" => Mixer::ICON,
        #[cfg(feature = "viz")]
        "view3d" => View3d::ICON,
        #[cfg(feature = "viz")]
        "graphs" => Graphs::ICON,
        #[cfg(feature = "viz")]
        "charts" => Charts::ICON,
        _ => return None,
    }))
}

/// The panel name each key saves under: `Panel::panel_name` on one side, the
/// host's key on the other.
const KEY_TO_PANEL: [(&str, &str); 13] = [
    ("explorer", "Explorer"),
    ("search", "Search"),
    ("editor", "Editor"),
    ("controls", "Controls"),
    ("data", "Data"),
    ("layout", "Layout"),
    ("overview", "Overview"),
    ("properties", "Properties"),
    ("appearance", "Appearance"),
    ("navigation", "Navigation"),
    ("console", "Console"),
    ("problems", "Problems"),
    ("mixer", "Mixer"),
];

/// The panes the "viz" feature adds: the vendored 3D core and the chart layer.
#[cfg(feature = "viz")]
const VIZ_PANELS: [(&str, &str); 3] = [
    ("view3d", "3D View"),
    ("graphs", "2D Graphs"),
    ("charts", "Charts"),
];

/// Every panel key this build can rebuild, core panes first.
fn panels() -> Vec<(&'static str, &'static str)> {
    #[cfg_attr(not(feature = "viz"), allow(unused_mut))]
    let mut table = KEY_TO_PANEL.to_vec();
    #[cfg(feature = "viz")]
    table.extend(VIZ_PANELS);
    table
}

fn main() {
    let theme = std::env::args()
        .nth(1)
        .filter(|arg| !arg.starts_with("--"))
        .and_then(|name| THEMES.iter().position(|t| t.name == name))
        .or_else(|| THEMES.iter().position(|t| t.name == "violet_haze"))
        .unwrap_or(0);
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx: &mut App| {
        gpui_kit::init(cx);
        skin::apply(THEMES[theme].name, cx);
        lace_widgets::install_preset(THEMES[theme].name, cx);

        let bounds = Bounds::centered(None, size(px(1500.0), px(960.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Lace workbench".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| cx.new(move |cx| Workbench::new(theme, window, cx)))
            .detach_and_log_err(cx);
    });
}

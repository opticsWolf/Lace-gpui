//! Lace Theme Studio: build a custom Lace theme live.
//!
//! Left: an editor for every `ThemeSpec` field, the overridable colour
//! roles, LaceStyle geometry and the app profile (modern look, pill tabs,
//! dock geometry, sidebar focus). Right: a live Lace dock preview.
//!
//! ```sh
//! cargo run -p lace-theme-studio
//! ```

mod doc;
mod help;

use help::Setting;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::TaskExt as _;
use gpui_kit::base::dock::PanelView as BasePanelView;
use gpui_kit::component::button::{Button as KitButton, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox as KitCheckbox;
use gpui_kit::component::dock::{
    BasePanel, DockLayout, DockPlacement, Panel, PanelEvent, PanelHandle, PanelId,
};
use gpui_kit::component::input::{
    Input as KitInput, InputEvent, InputState, Textarea as KitTextarea, TextareaState,
};
use gpui_kit::component::list::ListItem as KitListItem;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::slider::{Slider as KitSlider, SliderState};
use gpui_kit::component::switch::Switch as KitSwitch;
use gpui_kit::component::theme::{ActiveTheme, Theme};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::*;

use lace_gpui::color::{self, Rgba};
use lace_gpui::contrast::{contrast_target, Role};
use lace_gpui::dock_icons::tab_label;
use lace_gpui::engine::{
    Contrast, Depth, HoverMode, Rel, Scrollbar, Selection, SideTabFlat, TabIndicator, ThemeSpec,
    TitleMode, Tokens,
};
use lace_gpui::geometry::{
    DockGeometryStyle, GeometryDockSkin, OutlineStyle, SplitterCap, SplitterColors,
    SplitterLength, SplitterStyle,
};
use lace_gpui::overrides::OverrideReport;
use lace_gpui::sidebar::{SidebarFocus, Sidebars};
use lace_gpui::skin::{self, WidgetStyle};
use lace_viz_gpui::{LinePlot, PlotStyle};
use lace_widgets::controls as lw;
use lace_widgets::controls::{CheckState, Tone};
use lace_widgets::glyph::{self, Dir};
use lace_widgets::style::{hsla, rules, ActiveStyle, LaceStyle, State};
use lace_widgets::views::{
    Column, Delegate, ItemModel, ItemView, Mode, SelectionMode, Value,
};

use doc::{AppDoc, DockPreset, SidebarFocusDoc, StyleDoc, StudioDoc, WidgetStyleDoc};

gpui_kit::actions!(lace_theme_studio, [UndoAction, RedoAction, SaveAction]);

const THEMES: &[&ThemeSpec] = &lace_gpui::themes::ALL;

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// A Lucide icon from gpui-kit's bundled assets, by file name.
fn lucide(name: &str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

/// The hover tooltip bubble for a Studio setting, painted by LaceStyle.
struct TipView(SharedString);

impl Render for TipView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        lw::tooltip(&style, State::NORMAL, self.0.clone()).max_w(px(300.))
    }
}

/// Wrap `el` in a hoverable row that shows `text` as a LaceStyle tooltip.
fn with_tip(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    el: impl IntoElement,
) -> impl IntoElement {
    let text = text.into();
    div()
        .id(id)
        .tooltip(move |_, cx| cx.new(|_| TipView(text.clone())).into())
        .child(el)
}

/// Wrap an editor row with the help text for `setting`.
fn setting_tip(id: impl Into<ElementId>, setting: Setting, el: impl IntoElement) -> impl IntoElement {
    with_tip(id, setting.text(), el)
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

/// A `div().on_click` callback (`ClickEvent` first).
fn div_click<V: 'static>(
    w: &WeakEntity<V>,
    f: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let f = on(w, move |this, (), window, cx| f(this, window, cx));
    move |_, window, cx| f((), window, cx)
}

/// A pane's body: window colour, LaceStyle text, scrolls when tall with a
/// LaceStyle scrollbar that shows only while scrolling, over the content.
fn scroll_pane(id: &'static str, style: &LaceStyle) -> lw::ScrollArea {
    lw::ScrollArea::with(id, pane(style)).scrollbars(lw::ScrollbarVisibility::Scrolling)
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
        .text_color(hsla(pal.window_text))
        .text_size(px(style.font_size))
}

/// A group box at its natural height.
fn natural(group: lw::GroupBox) -> Div {
    div().flex_none().child(group)
}

fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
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
    };
}

/// Give the dock a panel view and let Lace track it for restores.
fn panel_view<P: Panel>(panel: Entity<P>) -> Arc<dyn BasePanelView> {
    lace_gpui::restore::track(&panel);
    Arc::new(PanelHandle::new(panel))
}

// ---------------------------------------------------------------------------
// Preview panels
// ---------------------------------------------------------------------------

struct PreviewControls {
    focus: FocusHandle,
    line: Entity<InputState>,
    checks: [CheckState; 3],
    radio: usize,
    switch: bool,
    combo: usize,
    slider: f64,
    spin: f64,
    rating: usize,
    segment: usize,
    toggle: bool,
}

dock_panel!(PreviewControls, "Controls", "sliders-horizontal");

impl PreviewControls {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            line: input(window, cx, "Lace Theme Studio"),
            checks: [CheckState::Checked, CheckState::Unchecked, CheckState::Partial],
            radio: 0,
            switch: true,
            combo: 0,
            slider: 42.0,
            spin: 12.0,
            rating: 3,
            segment: 1,
            toggle: false,
        }
    }
}

impl Render for PreviewControls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();

        let buttons = lw::GroupBox::new("Buttons").child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    row()
                        .child(lw::PushButton::new("pv-push", "Push"))
                        .child(lw::PushButton::new("pv-default", "Default").default_button())
                        .child(lw::PushButton::new("pv-flat", "Flat").flat())
                        .child(
                            lw::PushButton::new("pv-toggle", "Toggle")
                                .checked(self.toggle)
                                .on_click(tap(&w, |c: &mut PreviewControls, _, _| {
                                    c.toggle = !c.toggle
                                })),
                        )
                        .child(lw::PushButton::new("pv-disabled", "Disabled").disabled(true)),
                )
                .child(
                    row()
                        .child(lw::PushButton::new("pv-danger", "Danger").tone(Tone::Danger))
                        .child(lw::PushButton::new("pv-warning", "Warning").tone(Tone::Warning))
                        .child(lw::PushButton::new("pv-success", "Success").tone(Tone::Success))
                        .child(lw::PushButton::new("pv-info", "Info").tone(Tone::Info))
                        .child(
                            lw::ToolButton::new("pv-tool", "Tool")
                                .auto_raise()
                                .checked(self.toggle)
                                .on_click(tap(&w, |c: &mut PreviewControls, _, _| {
                                    c.toggle = !c.toggle
                                })),
                        ),
                )
                .child(
                    row()
                        .child(
                            lw::Segmented::new("pv-seg", ["Left", "Middle", "Right"])
                                .selected(Some(self.segment))
                                .on_select(on(&w, |c: &mut PreviewControls, i: usize, _, _| {
                                    c.segment = i
                                })),
                        )
                        .child(
                            lw::Rating::new("pv-rating", self.rating)
                                .on_change(on(&w, |c: &mut PreviewControls, v: usize, _, _| {
                                    c.rating = v
                                })),
                        ),
                ),
        );

        let checks = lw::GroupBox::new("Checks, radios, switches").child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    row()
                        .gap(px(16.))
                        .child(
                            lw::CheckBox::new("pv-chk0")
                                .label("Checked")
                                .value(self.checks[0])
                                .on_change(on(&w, |c: &mut PreviewControls, v: CheckState, _, _| {
                                    c.checks[0] = v
                                })),
                        )
                        .child(
                            lw::CheckBox::new("pv-chk1")
                                .label("Unchecked")
                                .value(self.checks[1])
                                .on_change(on(&w, |c: &mut PreviewControls, v: CheckState, _, _| {
                                    c.checks[1] = v
                                })),
                        )
                        .child(
                            lw::CheckBox::new("pv-chk2")
                                .label("Partial")
                                .tristate(true)
                                .value(self.checks[2])
                                .on_change(on(&w, |c: &mut PreviewControls, v: CheckState, _, _| {
                                    c.checks[2] = v
                                })),
                        )
                        .child(lw::CheckBox::new("pv-chk-dis").label("Disabled").disabled(true)),
                )
                .child(
                    row()
                        .gap(px(16.))
                        .child(
                            lw::RadioButton::new("pv-rad0")
                                .label("Radio")
                                .checked(self.radio == 0)
                                .on_select(tap(&w, |c: &mut PreviewControls, _, _| c.radio = 0)),
                        )
                        .child(
                            lw::RadioButton::new("pv-rad1")
                                .label("Selected")
                                .checked(self.radio == 1)
                                .on_select(tap(&w, |c: &mut PreviewControls, _, _| c.radio = 1)),
                        )
                        .child(
                            lw::RadioButton::new("pv-rad2")
                                .label("Third")
                                .checked(self.radio == 2)
                                .on_select(tap(&w, |c: &mut PreviewControls, _, _| c.radio = 2)),
                        ),
                )
                .child(
                    row()
                        .gap(px(16.))
                        .child(
                            lw::Switch::new("pv-switch")
                                .label("Switch")
                                .checked(self.switch)
                                .on_change(on(&w, |c: &mut PreviewControls, v: bool, _, _| {
                                    c.switch = v
                                })),
                        )
                        .child(
                            lw::Switch::new("pv-switch-dis")
                                .label("Disabled")
                                .checked(true)
                                .disabled(true),
                        ),
                ),
        );

        let inputs = lw::GroupBox::new("Inputs").child(
            div()
                .grid()
                .grid_cols(2)
                .gap(px(8.))
                .child(lw::LineEdit::new("pv-line", &self.line))
                .child(
                    lw::ComboBox::new("pv-combo", ["Combo", "Second", "Third"])
                        .selected(Some(self.combo))
                        .on_select(on(&w, |c: &mut PreviewControls, i: usize, _, _| {
                            c.combo = i
                        })),
                )
                .child(
                    lw::SpinBox::new("pv-spin", self.spin)
                        .range(0., 100.)
                        .on_change(on(&w, |c: &mut PreviewControls, v: f64, _, _| c.spin = v)),
                )
                .child(
                    lw::SpinBox::new("pv-spin2", self.spin / 100.0)
                        .decimals(2)
                        .step(0.05)
                        .plus_minus()
                        .fill(),
                ),
        );

        let ranges = lw::GroupBox::new("Range").child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    lw::Slider::new("pv-slider", self.slider)
                        .on_change(on(&w, |c: &mut PreviewControls, v: f64, _, _| c.slider = v)),
                )
                .child(
                    lw::Slider::new("pv-slider2", self.slider * 0.6)
                        .ticks(lw::Ticks::Below, 10.0)
                        .on_change(on(&w, |c: &mut PreviewControls, v: f64, _, _| c.slider = v)),
                )
                .child(lw::ProgressBar::new(self.slider))
                .child(
                    row()
                        .gap(px(12.))
                        .child(lw::ProgressRing::new(self.slider / 100.0))
                        .child(lw::Spinner::default())
                        .child(
                            div()
                                .text_color(muted(&style))
                                .child(format!("{}%", self.slider.round())),
                        ),
                ),
        );

        let feedback = lw::GroupBox::new("Status, tags, tooltip & popup").child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    row()
                        .child(lw::Tag::new("Accent").tone(Tone::Accent))
                        .child(lw::Tag::new("Success").tone(Tone::Success))
                        .child(lw::Tag::new("Warning").tone(Tone::Warning))
                        .child(lw::Tag::new("Danger").tone(Tone::Danger))
                        .child(lw::Badge::count(3))
                        .child(lw::Link::new("pv-link", "A Lace link")),
                )
                .child(lw::Alert::new(
                    Tone::Info,
                    "Edits apply immediately; no Apply button.",
                ))
                .child(
                    row()
                        .gap(px(14.))
                        .child(lw::tooltip(
                            &style,
                            State::NORMAL,
                            "Tooltip painted by LaceStyle",
                        ))
                        .child(
                            lw::popup_panel(&style)
                                .px(px(8.))
                                .py(px(4.))
                                .child("Popup surface"),
                        ),
                ),
        );

        scroll_pane("pv-controls-scroll", &style).child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(natural(buttons))
                .child(natural(checks))
                .child(natural(inputs))
                .child(natural(ranges))
                .child(natural(feedback)),
        )
    }
}

struct PreviewData {
    focus: FocusHandle,
    filter: Entity<InputState>,
    table: Entity<ItemView>,
    notes: Entity<TextareaState>,
    alternating: bool,
}

dock_panel!(PreviewData, "Data", "table");

impl PreviewData {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        const LEVELS: [&str; 3] = ["low", "medium", "high"];
        let model = cx.new(|_| {
            let rows = (0..160).map(|i| {
                vec![
                    Value::from(format!("Row {i:03}")),
                    Value::from(LEVELS[i % 3]),
                    Value::Int(((i * 37) % 100) as i64),
                    Value::Bool(i % 3 == 0),
                    Value::Bool(i % 4 == 0),
                    Value::Float(((i * 13) % 101) as f64),
                ]
            });
            ItemModel::table(
                ["Name", "Level", "Amount", "Enabled", "Live", "Progress"],
                rows,
            )
        });
        let table = cx.new(|cx| {
            ItemView::new(&model, Mode::Table, cx)
                .column(0, Column::interactive(104.))
                .column(
                    1,
                    Column::interactive(78.).delegate(Delegate::choice(LEVELS)),
                )
                .column(
                    2,
                    Column::interactive(76.).delegate(Delegate::number(0., 100., 1., 0)),
                )
                .column(3, Column::fixed(56.).delegate(Delegate::Check))
                .column(4, Column::fixed(56.).delegate(Delegate::Switch))
                .column(5, Column::stretch().delegate(Delegate::Progress(100.)))
                .alternating(true)
                .sorting(true)
                .with_selected(&[2], cx)
        });
        let notes = cx.new(|cx| {
            TextareaState::new(window, cx).default_value(
                "A text area: LaceStyle's TextEdit, its scrollbar and selection follow the palette, \
                 frame radius and scrollbar geometry you set on the left.",
            )
        });
        Self {
            focus: cx.focus_handle(),
            filter: placeholder(window, cx, "Filter rows"),
            table,
            notes,
            alternating: true,
        }
    }
}

impl Render for PreviewData {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        pane(&style)
            .child(
                row()
                    .child(div().w(px(200.)).child(lw::LineEdit::new("pv-filter", &self.filter)))
                    .child(
                        lw::CheckBox::new("pv-alt")
                            .label("Alternating rows")
                            .checked(self.alternating)
                            .on_change(on(&w, |d: &mut PreviewData, v: CheckState, _, cx| {
                                d.alternating = v == CheckState::Checked;
                                let on = d.alternating;
                                d.table.update(cx, |table, cx| table.set_alternating(on, cx));
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(style.small_font_size))
                            .text_color(muted(&style))
                            .child("160 rows"),
                    ),
            )
            .child(div().flex_1().min_h_0().child(self.table.clone()))
            .child(
                div()
                    .flex_none()
                    .h(px(120.))
                    .child(
                        lw::GroupBox::new("Text area")
                            .child(lw::TextEdit::new("pv-notes", &self.notes)),
                    ),
            )
    }
}

struct PreviewChart {
    focus: FocusHandle,
    plot: Entity<LinePlot>,
    tab: usize,
    _theme_subscription: Subscription,
}

dock_panel!(PreviewChart, "Chart", "chart-line");

impl PreviewChart {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut plot = LinePlot::new(PlotStyle::from_theme(cx.theme()));
        let series = plot.add_series("signal");
        plot.extend(
            series,
            (0..256).map(|i| {
                let t = f64::from(i) / 255.0;
                let x = 400.0 + 1000.0 * t;
                let peak = |mu: f64, width: f64| 1.0 / (1.0 + ((t - mu) / width).powi(2));
                let y = 0.08 + peak(0.31, 0.035) + 0.55 * peak(0.66, 0.06);
                (x, y)
            }),
        );
        plot.set_x_domain([400.0, 1400.0]);
        plot.set_y_domain(Some([0.0, 1.7]));
        let plot = cx.new(|_| plot);
        let _theme_subscription = cx.observe_global::<Theme>(|this: &mut Self, cx| {
            let style = PlotStyle::from_theme(cx.theme());
            this.plot.update(cx, |plot, _| plot.set_style(style));
            cx.notify();
        });
        Self {
            focus: cx.focus_handle(),
            plot,
            tab: 0,
            _theme_subscription,
        }
    }
}

impl Render for PreviewChart {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let tab_body = match self.tab {
            0 => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child("The line plot takes its PlotStyle from the active gpui-kit theme."),
            _ => div()
                .size_full()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(lw::tooltip(&style, State::hover(), "Tooltip on hover"))
                .child(
                    lw::popup_panel(&style)
                        .px(px(10.))
                        .py(px(6.))
                        .child("Popup panel"),
                ),
        };
        scroll_pane("pv-chart-scroll", &style)
            .child(
                div().flex_none().h(px(230.)).child(
                    lw::GroupBox::new("lace-viz · LinePlot")
                        .child(div().flex_1().min_h_0().child(self.plot.clone())),
                ),
            )
            .child(
                div().flex_none().h(px(150.)).child(lw::TabWidget::new(
                    lw::TabBar::new("pv-tabs", ["Chart notes", "Popup & tooltip"])
                        .current(self.tab)
                        .on_select(on(&w, |c: &mut PreviewChart, i: usize, _, _| c.tab = i)),
                    tab_body,
                )),
            )
    }
}

struct PreviewGallery {
    focus: FocusHandle,
    // Buttons and selection controls.
    toggle: bool,
    segment: usize,
    check: [CheckState; 2],
    rating: usize,
    switch: bool,
    // Inputs and ranges.
    line: Entity<InputState>,
    line_masked: Entity<InputState>,
    line_disabled: Entity<InputState>,
    line_focus: Entity<InputState>,
    combo: usize,
    combo_edit: Entity<InputState>,
    spin: f64,
    text: Entity<TextareaState>,
    text_disabled: Entity<TextareaState>,
    slider: f64,
    dynamic: f64,
    dial: f64,
    // Tabs, navigation and layout.
    tab_north: usize,
    tab_south: usize,
    tab_west: usize,
    tab_east: usize,
    page: usize,
    step: usize,
    tool_box: usize,
    menu_nav: lw::MenuNav,
    menu_hover: lw::MenuHover,
    // Item views.
    list: Entity<ItemView>,
    tree: Entity<ItemView>,
    // gpui-kit stock widgets.
    stock_input: Entity<InputState>,
    stock_textarea: Entity<TextareaState>,
    stock_slider: Entity<SliderState>,
    stock_check: bool,
    stock_switch: bool,
}

dock_panel!(PreviewGallery, "Gallery", "layout-grid");

/// Give a menu's submenus their time: look at the pointer again once *wait*
/// is up, for as long as the menu (*menu* of the view) asks to.
fn wait_menu<V: 'static>(
    wait: Option<lw::MenuWait>,
    entries: Rc<Vec<lw::MenuEntry>>,
    menu: fn(&mut V) -> (&mut lw::MenuHover, &mut lw::MenuNav),
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let Some(wait) = wait else { return };
    cx.spawn_in(window, async move |view, cx| {
        cx.background_executor().timer(wait.after()).await;
        let _ = view.update_in(cx, |v, window, cx| {
            let (hover, nav) = menu(v);
            let again = hover.settle(nav, &entries, wait, window.mouse_position().x);
            wait_menu(again, entries, menu, window, cx);
            cx.notify();
        });
    })
    .detach();
}

fn gallery_menu_entries() -> Vec<lw::MenuEntry> {
    vec![
        lw::MenuEntry::section("Edit"),
        lw::MenuEntry::action(lw::MenuAction::new("Undo").shortcut("Ctrl+Z")),
        lw::MenuEntry::action(lw::MenuAction::new("Redo").shortcut("Ctrl+Y").disabled(true)),
        lw::MenuEntry::Separator,
        lw::MenuEntry::action(lw::MenuAction::new("Show grid").checked(true)),
        lw::MenuEntry::action(lw::MenuAction::new("Snap to grid").radio(true)),
        lw::MenuEntry::action(lw::MenuAction::new("Snap to guides").radio(false)),
        lw::MenuEntry::Separator,
        lw::MenuEntry::submenu(
            lw::MenuAction::new("Theme"),
            vec![
                lw::MenuEntry::action(lw::MenuAction::new("Midnight")),
                lw::MenuEntry::action(lw::MenuAction::new("Dracula")),
                lw::MenuEntry::submenu(
                    lw::MenuAction::new("More"),
                    vec![lw::MenuEntry::action(lw::MenuAction::new("Custom…"))],
                ),
            ],
        ),
    ]
}

impl PreviewGallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let list_model = cx.new(|_| {
            ItemModel::list([
                "src/engine.rs",
                "src/overrides.rs",
                "src/geometry.rs",
                "src/sidebar.rs",
                "src/skin.rs",
                "src/themes.rs",
                "lace-widgets/style",
                "lace-widgets/views",
            ])
        });
        let list = cx.new(|cx| {
            ItemView::new(&list_model, Mode::List, cx)
                .alternating(true)
                .with_selected(&[1], cx)
        });

        let tree_model = cx.new(|_| {
            let mut model = ItemModel::new(["Name", "Kind"]);
            let groups: [(&str, &[&str]); 3] = [
                ("theme-studio", &["main.rs", "doc.rs", "help.rs"]),
                ("lace-widgets", &["controls", "views", "style"]),
                ("src", &["engine.rs", "overrides.rs", "geometry.rs"]),
            ];
            for (gi, (folder, files)) in groups.into_iter().enumerate() {
                let parent =
                    model.add_row(None, vec![Value::from(folder), Value::from("folder")]);
                for file in files {
                    let kind = if file.contains('.') { "file" } else { "folder" };
                    model.add_row(Some(parent), vec![(*file).into(), kind.into()]);
                }
                model.set_expanded(parent, gi == 0);
            }
            model
        });
        let tree = cx.new(|cx| {
            ItemView::new(&tree_model, Mode::Tree, cx)
                .column(0, Column::interactive(170.))
                .column(1, Column::stretch())
                .selection_mode(SelectionMode::Extended)
                .sorting(true)
                .alternating(true)
                .with_selected(&[2], cx)
        });

        let entries = gallery_menu_entries();
        let menu_nav = lw::MenuNav::first(&entries);

        Self {
            focus: cx.focus_handle(),
            toggle: true,
            segment: 1,
            check: [CheckState::Checked, CheckState::Unchecked],
            rating: 4,
            switch: true,
            line: input(window, cx, "A Lace line edit"),
            line_masked: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .default_value("secret-token")
            }),
            line_disabled: input(window, cx, "Disabled field"),
            line_focus: input(window, cx, "Focused field"),
            combo: 0,
            combo_edit: input(window, cx, "Editable combo"),
            spin: 42.0,
            text: cx.new(|cx| {
                TextareaState::new(window, cx).default_value(
                    "A Lace TextEdit: LaceStyle's TextEdit, its scrollbar and selection follow \
                     the palette, frame radius and scrollbar geometry.",
                )
            }),
            text_disabled: cx.new(|cx| {
                TextareaState::new(window, cx).default_value("Disabled text edit")
            }),
            slider: 58.0,
            dynamic: 250.0,
            dial: 135.0,
            tab_north: 0,
            tab_south: 0,
            tab_west: 0,
            tab_east: 0,
            page: 2,
            step: 1,
            tool_box: 0,
            menu_nav,
            menu_hover: lw::MenuHover::default(),
            list,
            tree,
            stock_input: input(window, cx, "gpui-kit Input"),
            stock_textarea: cx.new(|cx| {
                TextareaState::new(window, cx).default_value("gpui-kit Textarea")
            }),
            stock_slider: cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(100.)
                    .step(1.)
                    .default_value(64.)
            }),
            stock_check: true,
            stock_switch: true,
        }
    }
}

impl Render for PreviewGallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let pal = *style.pal(State::NORMAL);
        let line = hsla(rules::frame_line(&style, State::NORMAL));
        let w = cx.entity().downgrade();
        let focused = State {
            focused: true,
            ..State::NORMAL
        };

        let buttons = lw::GroupBox::new("Buttons, tool buttons & split").child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    row()
                        .child(
                            lw::PushButton::new("g-icon", "Apply")
                                .icon(|c| glyph::check_mark(c).into_any_element()),
                        )
                        .child(
                            div().w(px(38.)).child(
                                lw::PushButton::new("g-collapse", "Collapsible")
                                    .icon(|c| glyph::dash(c).into_any_element())
                                    .collapsible(),
                            ),
                        )
                        .child(lw::ToolButton::new("g-tool", "Tool"))
                        .child(lw::ToolButton::new("g-raise", "Raise").auto_raise())
                        .child(lw::ToolButton::new("g-split", "Split").split())
                        .child(
                            lw::ToolButton::new("g-tool-check", "Checked")
                                .checked(self.toggle)
                                .on_click(tap(&w, |g: &mut PreviewGallery, _, _| {
                                    g.toggle = !g.toggle
                                })),
                        )
                        .child(lw::ToolButton::new("g-tool-dis", "Disabled").disabled(true)),
                )
                .child(
                    row()
                        .child(lw::ToolButton::new("g-tool-icon", "").icon(glyph::chevron(
                            Dir::Down,
                            hsla(pal.button_text),
                            0.0,
                        )))
                        .child(
                            lw::Segmented::new("g-seg", ["Alpha", "Beta", "Gamma"])
                                .selected(Some(self.segment))
                                .on_select(on(
                                    &w,
                                    |g: &mut PreviewGallery, i: usize, _, _| g.segment = i,
                                )),
                        )
                        .child(
                            lw::Segmented::new("g-seg-dis", ["One", "Two"])
                                .selected(Some(0))
                                .disabled(true),
                        ),
                )
                .child(
                    lw::ButtonRow::new("g-btn-row")
                        .button(
                            lw::PushButton::new("g-br-apply", "Apply changes")
                                .icon(|c| glyph::check_mark(c).into_any_element()),
                        )
                        .button(
                            lw::PushButton::new("g-br-remove", "Remove")
                                .icon(|c| glyph::dash(c).into_any_element()),
                        )
                        .button(
                            lw::PushButton::new("g-br-expand", "Expand all")
                                .icon(|c| glyph::chevron(Dir::Down, c, 0.0).into_any_element()),
                        )
                        .button(
                            lw::PushButton::new("g-br-close", "Close")
                                .icon(|c| glyph::cross(c, 8.0).into_any_element()),
                        ),
                )
                .child(
                    row().gap(px(14.))
                        .child(
                            lw::CheckBox::new("g-check")
                                .label("Checked")
                                .value(self.check[0])
                                .on_change(on(&w, |g: &mut PreviewGallery, v: CheckState, _, _| {
                                    g.check[0] = v
                                })),
                        )
                        .child(
                            lw::CheckBox::new("g-check2")
                                .label("Unchecked")
                                .value(self.check[1])
                                .on_change(on(&w, |g: &mut PreviewGallery, v: CheckState, _, _| {
                                    g.check[1] = v
                                })),
                        )
                        .child(
                            lw::Switch::new("g-switch")
                                .label("Switch")
                                .checked(self.switch)
                                .on_change(on(&w, |g: &mut PreviewGallery, v: bool, _, _| {
                                    g.switch = v
                                })),
                        )
                        .child(
                            lw::Rating::new("g-rating", self.rating).on_change(on(
                                &w,
                                |g: &mut PreviewGallery, v: usize, _, _| g.rating = v,
                            )),
                        ),
                ),
        );

        let containers = lw::GroupBox::new("Group boxes, separators & collapsibles").child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(lw::Separator::horizontal().label("Horizontal separator with caption"))
                .child(
                    row().gap(px(10.)).h(px(24.)).child(lw::Separator::vertical()).child(
                        div()
                            .text_color(muted(&style))
                            .child("Vertical separator beside text"),
                    ),
                )
                .child(
                    lw::CollapsibleGroupBox::new("g-coll-open", "Collapsible box (open)")
                        .child(div().child("Open by default; click the title to fold.")),
                )
                .child(
                    lw::CollapsibleGroupBox::new("g-coll-closed", "Collapsible box (closed)")
                        .default_open(false)
                        .child(div().child("Hidden until opened.")),
                )
                .child(
                    lw::CollapsibleGroupBox::new("g-coll-dis", "Disabled collapsible")
                        .disabled(true)
                        .child(div().child("Disabled box")),
                )
                .child(
                    div()
                        .text_size(px(style.small_font_size))
                        .text_color(muted(&style))
                        .child("Generic frame_box below; GroupBox chrome is the section container."),
                )
                .child(
                    lw::frame_box(&style, State::NORMAL)
                        .p(px(8.))
                        .child("frame_box(&style, State::NORMAL)"),
                ),
        );

        let tabs = lw::GroupBox::new("Tabs & tool box").child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .h(px(120.))
                        .child(
                            div().flex_1().min_w_0().child(lw::TabWidget::new(
                                lw::TabBar::new("g-tab-north", ["General", "Appearance", "Advanced"])
                                    .current(self.tab_north)
                                    .on_select(on(&w, |g: &mut PreviewGallery, i: usize, _, _| {
                                        g.tab_north = i
                                    })),
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(["North tab 1", "North tab 2", "North tab 3"][self.tab_north]),
                            )),
                        )
                        .child(
                            div().flex_1().min_w_0().child(lw::TabWidget::new(
                                lw::TabBar::new("g-tab-south", ["Output", "Debug"])
                                    .position(lw::TabPosition::South)
                                    .current(self.tab_south)
                                    .on_select(on(&w, |g: &mut PreviewGallery, i: usize, _, _| {
                                        g.tab_south = i
                                    })),
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(["South tab 1", "South tab 2"][self.tab_south]),
                            )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .h(px(110.))
                        .child(
                            div().flex_1().min_w_0().child(lw::TabWidget::new(
                                lw::TabBar::new("g-tab-west", ["One", "Two", "Three"])
                                    .position(lw::TabPosition::West)
                                    .current(self.tab_west)
                                    .on_select(on(&w, |g: &mut PreviewGallery, i: usize, _, _| {
                                        g.tab_west = i
                                    })),
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(format!("West tab {}", self.tab_west + 1)),
                            )),
                        )
                        .child(
                            div().flex_1().min_w_0().child(lw::TabWidget::new(
                                lw::TabBar::new("g-tab-east", ["Alpha", "Beta"])
                                    .position(lw::TabPosition::East)
                                    .current(self.tab_east)
                                    .on_select(on(&w, |g: &mut PreviewGallery, i: usize, _, _| {
                                        g.tab_east = i
                                    })),
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(format!("East tab {}", self.tab_east + 1)),
                            )),
                        ),
                )
                .child(
                    row().items_start().gap(px(12.)).child(
                        div().w(px(250.)).h(px(100.)).child(lw::TabWidget::new(
                            lw::TabBar::new("g-tab-close", ["Closable", "Disabled", "Third"])
                                .closable()
                                .disable_tab(1)
                                .current(0),
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child("Closable tab bar (middle tab disabled)"),
                        )),
                    )
                    .child(
                        row()
                            .gap(px(6.))
                            .pt(px(4.))
                            .child(
                                div()
                                    .text_size(px(style.small_font_size))
                                    .text_color(muted(&style))
                                    .child("TabClose:"),
                            )
                            .child(lw::TabClose::new("g-tabclose0").selected(true))
                            .child(lw::TabClose::new("g-tabclose1"))
                            .child(lw::TabClose::new("g-tabclose2").disabled(true)),
                    ),
                )
                .child(
                    div().h(px(150.)).child(
                        lw::ToolBox::new("g-toolbox")
                            .page("General", div().child("Tool box page, like Qt's QToolBox."))
                            .page("Advanced", div().child("Only one page is open at a time."))
                            .page("About", div().child("LaceStyle chrome inside the preview."))
                            .current(self.tool_box)
                            .on_select(on(&w, |g: &mut PreviewGallery, i: usize, _, _| {
                                g.tool_box = i
                            })),
                    ),
                ),
        );

        let chrome = lw::GroupBox::new("Splitter, scrollbars & chrome").child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().h(px(110.)).child(
                    lw::Splitter::new("g-split")
                        .pane(
                            lw::frame_box(&style, State::NORMAL)
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child("Splitter pane 1"),
                            1.0,
                        )
                        .pane(
                            lw::frame_box(&style, State::NORMAL)
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child("Splitter pane 2"),
                            1.0,
                        ),
                ))
                .child(
                    row().h(px(24.))
                        .child(div().h(px(22.)).child(lw::toolbar_handle(&style, State::NORMAL, false)))
                        .child(div().h(px(22.)).child(lw::toolbar_separator(&style, State::NORMAL, false)))
                        .child(lw::size_grip(&style, State::NORMAL))
                        .child(div().flex_1().min_w_0().child(lw::frame_line(&style, State::NORMAL, false))),
                )
                .child(
                    row().items_end().gap(px(12.))
                        .child(div().h(px(100.)).w(px(style.scrollbar_width.max(8.))).child(
                            lw::Scrollbar::new("g-vbar", 30., 100., 30.).vertical(),
                        ))
                        .child(div().h(px(100.)).w(px(style.scrollbar_width.max(8.))).child(
                            lw::Scrollbar::new("g-vbar-hover", 30., 100., 30.)
                                .vertical()
                                .state(State::hover(), true),
                        ))
                        .child(div().flex_1().min_w_0().child(
                            div().w(px(220.)).child(lw::Scrollbar::new("g-hbar", 40., 100., 30.)),
                        )),
                ),
        );

        let entries = Rc::new(gallery_menu_entries());
        let menu_nav = self.menu_nav.clone();
        let entries_hover = entries.clone();
        let w_menu = w.clone();
        let menu = lw::Menu::new("g-menu", entries.clone(), menu_nav)
            .title("Open menu")
            .on_hover(move |path: &[usize], window, cx| {
                let entries = entries_hover.clone();
                let _ = w_menu.update(cx, |g: &mut PreviewGallery, cx| {
                    let wait = g.menu_hover.enter(&mut g.menu_nav, path);
                    wait_menu(wait, entries, |g| (&mut g.menu_hover, &mut g.menu_nav), window, cx);
                    cx.notify();
                });
            });
        let context_menu = lw::popup_panel(&style)
            .p(px(4.))
            .flex()
            .flex_col()
            .w(px(200.))
            .child(lw::MenuItem::new("g-mi-new", "New item").shortcut("Ctrl+N"))
            .child(lw::MenuItem::new("g-mi-open", "Open…").shortcut("Ctrl+O"))
            .child(lw::menu_separator(&style))
            .child(lw::MenuItem::new("g-mi-check", "Show grid").checked(true))
            .child(lw::MenuItem::new("g-mi-radio", "Snap to grid").radio(true))
            .child(lw::MenuItem::new("g-mi-sub", "More").submenu())
            .child(lw::MenuItem::new("g-mi-dis", "Disabled").disabled(true));
        let menus = lw::GroupBox::new("Menus & context menu").child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    row().gap(px(2.))
                        .child(lw::MenuBarItem::new("g-mb-file", "File"))
                        .child(lw::MenuBarItem::new("g-mb-edit", "Edit"))
                        .child(lw::MenuBarItem::new("g-mb-view", "View"))
                        .child(lw::MenuBarItem::new("g-mb-dis", "Disabled").disabled(true)),
                )
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(14.))
                        .child(menu)
                        .child(context_menu),
                )
                .child(
                    div()
                        .text_size(px(style.small_font_size))
                        .text_color(muted(&style))
                        .child("Left: a hover-navigable Menu with sections, checks, radios and submenus. Right: popup_panel + MenuItem rows."),
                ),
        );

        let inputs = lw::GroupBox::new("Inputs, combos & spin boxes").child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    row().items_end().gap(px(10.))
                        .child(
                            div().w(px(175.)).child(lw::LineEdit::new("g-line", &self.line)),
                        )
                        .child(
                            div().w(px(175.))
                                .child(lw::LineEdit::new("g-line-masked", &self.line_masked)),
                        )
                        .child(
                            div().w(px(175.)).child(
                                lw::LineEdit::new("g-line-disabled", &self.line_disabled)
                                    .disabled(true),
                            ),
                        ),
                )
                .child(
                    row().items_end().gap(px(10.))
                        .child(
                            div().w(px(175.)).child(
                                lw::ComboBox::new("g-combo", ["Combo", "Second", "Third"])
                                    .selected(Some(self.combo))
                                    .on_select(on(&w, |g: &mut PreviewGallery, i: usize, _, _| {
                                        g.combo = i
                                    })),
                            ),
                        )
                        .child(
                            div().w(px(175.)).child(
                                lw::ComboBox::new("g-combo-dis", ["Disabled", "Other"])
                                    .selected(Some(0))
                                    .disabled(true),
                            ),
                        )
                        .child(
                            div().w(px(175.))
                                .child(lw::ComboBox::new("g-combo-edit", ["Editable", "Other"]).editable(&self.combo_edit)),
                        ),
                )
                .child(
                    row().items_end().gap(px(10.))
                        .child(div().w(px(110.)).child(
                            lw::SpinBox::new("g-spin", self.spin)
                                .range(0., 100.)
                                .prefix("$")
                                .suffix(" px")
                                .on_change(on(&w, |g: &mut PreviewGallery, v: f64, _, _| {
                                    g.spin = v
                                })),
                        ))
                        .child(div().w(px(110.)).child(
                            lw::SpinBox::new("g-spin2", 12.5)
                                .decimals(2)
                                .step(0.05)
                                .plus_minus(),
                        ))
                        .child(div().w(px(110.)).child(
                            lw::SpinBox::new("g-spin3", 42.).read_only(true).no_buttons(),
                        ))
                        .child(div().w(px(110.)).child(
                            lw::SpinBox::new("g-spin4", 7.).disabled(true),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .h(px(84.))
                        .child(div().flex_1().min_w_0().child(lw::TextEdit::new("g-text", &self.text)))
                        .child(
                            div().w(px(220.)).child(
                                lw::TextEdit::new("g-text-disabled", &self.text_disabled)
                                    .disabled(true),
                            ),
                        ),
                ),
        );

        let ranges = lw::GroupBox::new("Range, dials & progress").child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    row().items_start().gap(px(14.))
                        .child(
                            div().flex_1().min_w_0().flex().flex_col().gap(px(8.))
                                .child(
                                    lw::Slider::new("g-slider", self.slider)
                                        .on_change(on(&w, |g: &mut PreviewGallery, v: f64, _, _| {
                                            g.slider = v
                                        })),
                                )
                                .child(
                                    lw::Slider::new("g-slider-above", self.slider * 0.7)
                                        .ticks(lw::Ticks::Above, 10.0),
                                )
                                .child(
                                    lw::Slider::new("g-slider-both", self.slider * 0.4)
                                        .ticks(lw::Ticks::Both, 25.0),
                                )
                                .child(
                                    lw::DynamicSlider::new("g-dyn", self.dynamic)
                                        .range(lw::DynamicRange::new().decimals(0))
                                        .show_limits(true)
                                        .on_change(on(&w, |g: &mut PreviewGallery, v: f64, _, _| {
                                            g.dynamic = v
                                        })),
                                ),
                        )
                        .child(
                            div().w(px(28.)).h(px(122.))
                                .child(lw::Slider::new("g-slider-v", 35.0).vertical()),
                        )
                        .child(
                            div().flex().flex_col().items_center().gap(px(6.))
                                .child(
                                    lw::Dial::new("g-dial", self.dial)
                                        .range(0., 360.)
                                        .notches(30.)
                                        .diameter(58.)
                                        .on_change(on(&w, |g: &mut PreviewGallery, v: f64, _, _| {
                                            g.dial = v
                                        })),
                                )
                                .child(format!("{:.0}°", self.dial)),
                        )
                        .child(
                            div().flex().flex_col().items_center().gap(px(6.))
                                .child(
                                    lw::Dial::new("g-dial-dis", 220.0)
                                        .range(0., 360.)
                                        .notches(45.)
                                        .diameter(58.)
                                        .disabled(true),
                                )
                                .child(div().text_color(muted(&style)).child("Disabled dial")),
                        ),
                )
                .child(
                    div().flex().flex_col().gap(px(8.))
                        .child(lw::ProgressBar::new(self.slider))
                        .child(lw::ProgressBar::new(0.0).busy())
                        .child(lw::ProgressBar::new(58.0).disabled(true))
                        .child(
                            row().items_end().gap(px(14.))
                                .child(div().h(px(64.)).child(
                                    lw::ProgressBar::new(65.0).vertical().thickness(10.),
                                ))
                                .child(lw::ProgressRing::new(self.slider / 100.0))
                                .child(lw::ProgressRing::new(0.72).size(28.0).no_label())
                                .child(lw::ProgressRing::new(0.4).size(32.0).disabled(true))
                                .child(lw::Spinner::default())
                                .child(lw::Spinner::new(28.0)),
                        ),
                )
                .child(
                    row().gap(px(12.)).items_center()
                        .child(lw::Skeleton::circle(28.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(lw::Skeleton::block(160.0, 10.0))
                                .child(lw::Skeleton::block(110.0, 10.0))
                                .child(lw::Skeleton::line(10.0)),
                        ),
                ),
        );

        let status = lw::GroupBox::new("Status, tags, avatars, links & toasts").child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    row().gap(px(14.))
                        .child(lw::Badge::count(7).on(lw::Avatar::new("Lace Style")))
                        .child(
                            lw::Badge::dot()
                                .tone(Tone::Success)
                                .on(lw::Avatar::new("Gpui Kit").tone(Tone::Info)),
                        )
                        .child(
                            lw::Badge::count(120)
                                .max(99)
                                .on(lw::Avatar::new("Weave").tone(Tone::Neutral)),
                        )
                        .child(lw::Avatar::new("Small").size(24.0).tone(Tone::Warning)),
                )
                .child(
                    row().gap(px(6.))
                        .child(lw::Tag::new("Accent").tone(Tone::Accent))
                        .child(lw::Tag::new("Success").tone(Tone::Success))
                        .child(lw::Tag::new("Warning").tone(Tone::Warning))
                        .child(lw::Tag::new("Danger").tone(Tone::Danger))
                        .child(lw::Tag::new("Info").tone(Tone::Info))
                        .child(lw::Tag::new("Neutral").tone(Tone::Neutral).outline())
                        .child(lw::Tag::new("Pill").pill())
                        .child(lw::Tag::new("Disabled").disabled(true)),
                )
                .child(lw::Alert::new(Tone::Info, "Info alert: edits apply immediately."))
                .child(
                    lw::Alert::new(Tone::Success, "Success alert: theme published.")
                        .title("Saved"),
                )
                .child(lw::Alert::new(Tone::Warning, "Warning alert: contrast was lifted."))
                .child(lw::Alert::new(Tone::Danger, "Danger alert: invalid colour value."))
                .child(
                    row().gap(px(14.))
                        .child(lw::Link::new("g-link", "A Lace link"))
                        .child(
                            div()
                                .text_size(px(style.small_font_size))
                                .text_color(muted(&style))
                                .child("Muted placeholder-coloured text"),
                        ),
                )
                .child(
                    row().gap(px(8.))
                        .child(
                            lw::PushButton::new("g-toast-info", "Info toast").on_click(|window, cx| {
                                window.push_notification(
                                    Notification::info("Edits apply to every preview live.").title("Info"),
                                    cx,
                                );
                            }),
                        )
                        .child(
                            lw::PushButton::new("g-toast-ok", "Success toast").on_click(|window, cx| {
                                window.push_notification(
                                    Notification::success("Theme tokens rebuilt.").title("Applied"),
                                    cx,
                                );
                            }),
                        )
                        .child(
                            lw::PushButton::new("g-toast-err", "Error toast").on_click(|window, cx| {
                                window.push_notification(
                                    Notification::error("A token could not be resolved.")
                                        .title("Something went wrong"),
                                    cx,
                                );
                            }),
                        ),
                ),
        );

        let nav = lw::GroupBox::new("Navigation").child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    lw::Breadcrumb::new("g-crumbs", ["Home", "Projects", "Lace", "Theme Studio"]),
                )
                .child(
                    lw::Pagination::new("g-pages", self.page, 9).on_select(on(
                        &w,
                        |g: &mut PreviewGallery, p: usize, _, _| g.page = p,
                    )),
                )
                .child(
                    lw::Stepper::new("g-steps", ["Seed", "Derive", "Enforce", "Publish"])
                        .current(self.step)
                        .on_select(on(&w, |g: &mut PreviewGallery, i: usize, _, _| {
                            g.step = i
                        })),
                ),
        );

        let views = div()
            .flex()
            .gap(px(10.))
            .h(px(205.))
            .child(
                div().flex_1().min_w_0().child(
                    lw::GroupBox::new("ItemView · List mode")
                        .child(div().flex_1().min_h_0().child(self.list.clone())),
                ),
            )
            .child(
                div().flex_1().min_w_0().child(
                    lw::GroupBox::new("ItemView · Tree mode")
                        .child(div().flex_1().min_h_0().child(self.tree.clone())),
                ),
            );

        let scroll_lines = |prefix: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(4.))
                .children((0..14).map(move |i| {
                    div()
                        .text_size(px(style.small_font_size))
                        .child(format!("{prefix} row {i:02}"))
                }))
        };
        let scrolls = lw::GroupBox::new("ScrollArea visibility").child(
            row().items_start().gap(px(12.))
                .child(
                    div().flex().flex_col().gap(px(4.))
                        .child(
                            div()
                                .text_size(px(style.small_font_size))
                                .text_color(muted(&style))
                                .child("Always"),
                        )
                        .child(div().w(px(190.)).h(px(92.)).child(
                            lw::ScrollArea::with(
                                "g-scroll-always",
                                scroll_lines("Always"),
                            )
                            .scrollbars(lw::ScrollbarVisibility::Always),
                        )),
                )
                .child(
                    div().flex().flex_col().gap(px(4.))
                        .child(
                            div()
                                .text_size(px(style.small_font_size))
                                .text_color(muted(&style))
                                .child("Scrolling"),
                        )
                        .child(div().w(px(190.)).h(px(92.)).child(
                            lw::ScrollArea::with(
                                "g-scroll-scrolling",
                                scroll_lines("Scrolling"),
                            )
                            .scrollbars(lw::ScrollbarVisibility::Scrolling),
                        )),
                )
                .child(
                    div().flex().flex_col().gap(px(4.))
                        .child(
                            div()
                                .text_size(px(style.small_font_size))
                                .text_color(muted(&style))
                                .child("Hover"),
                        )
                        .child(div().w(px(190.)).h(px(92.)).child(
                            lw::ScrollArea::with("g-scroll-hover", scroll_lines("Hover"))
                                .scrollbars(lw::ScrollbarVisibility::Hover),
                        )),
                ),
        );

        let disabled_focused = lw::GroupBox::new("Disabled & focused states").child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    row()
                        .child(lw::PushButton::new("g-focus-btn", "Focused").state(focused))
                        .child(lw::PushButton::new("g-focus-dis", "Disabled").disabled(true))
                        .child(lw::ToolButton::new("g-focus-tool", "Focused").state(focused))
                        .child(lw::ToolButton::new("g-focus-tool-dis", "Disabled").disabled(true))
                        .child(
                            lw::CheckBox::new("g-focus-check")
                                .label("Focused")
                                .checked(true)
                                .state(focused),
                        )
                        .child(
                            lw::RadioButton::new("g-focus-radio")
                                .label("Focused")
                                .checked(true)
                                .state(focused),
                        )
                        .child(
                            lw::Switch::new("g-focus-switch")
                                .label("Focused")
                                .checked(true)
                                .state(focused),
                        ),
                )
                .child(
                    row().items_end()
                        .child(div().w(px(170.)).child(
                            lw::LineEdit::new("g-focus-line", &self.line_focus).state(focused),
                        ))
                        .child(div().w(px(170.)).child(
                            lw::ComboBox::new("g-focus-combo", ["Focused", "Other"])
                                .selected(Some(0))
                                .state(focused),
                        ))
                        .child(div().w(px(110.)).child(
                            lw::SpinBox::new("g-focus-spin", self.spin)
                                .range(0., 100.)
                                .state(focused),
                        ))
                        .child(
                            lw::Segmented::new("g-focus-seg", ["One", "Two"])
                                .selected(Some(0))
                                .state(focused),
                        ),
                )
                .child(
                    row().gap(px(12.))
                        .child(
                            div().flex_1().min_w_0()
                                .child(lw::Slider::new("g-focus-slider", 50.0).state(focused)),
                        )
                        .child(div().flex_1().min_w_0().child(
                            lw::Slider::new("g-focus-slider-dis", 50.0).disabled(true),
                        ))
                        .child(lw::Rating::new("g-focus-rating", 3).disabled(true))
                        .child(
                            lw::GroupBox::new("Disabled box")
                                .disabled(true)
                                .child(div().child("Disabled group box")),
                        ),
                ),
        );

        let kit_stock = lw::GroupBox::new("gpui-kit stock widgets").child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    row().gap(px(6.))
                        .child(KitButton::new("g-kit-btn").label("Default"))
                        .child(KitButton::new("g-kit-primary").label("Primary").primary())
                        .child(KitButton::new("g-kit-danger").label("Danger").danger())
                        .child(KitButton::new("g-kit-ghost").label("Ghost").ghost())
                        .child(KitButton::new("g-kit-outline").label("Outline").outline())
                        .child(KitButton::new("g-kit-small").label("Small").small())
                        .child(KitButton::new("g-kit-large").label("Large").large())
                        .child(KitButton::new("g-kit-dis").label("Disabled").disabled(true)),
                )
                .child(
                    row().items_center().gap(px(12.))
                        .child(div().w(px(190.)).child(KitInput::new(&self.stock_input)))
                        .child(
                            KitCheckbox::new("g-kit-check")
                                .label("Checkbox")
                                .checked(self.stock_check)
                                .on_change(cx.listener(
                                    |g: &mut PreviewGallery, checked: &bool, _, cx| {
                                        g.stock_check = *checked;
                                        cx.notify();
                                    },
                                )),
                        )
                        .child(KitCheckbox::new("g-kit-check-dis").label("Disabled").disabled(true))
                        .child(
                            KitSwitch::new("g-kit-switch")
                                .label("Switch")
                                .checked(self.stock_switch)
                                .on_change(cx.listener(
                                    |g: &mut PreviewGallery, checked: &bool, _, cx| {
                                        g.stock_switch = *checked;
                                        cx.notify();
                                    },
                                )),
                        )
                        .child(KitSwitch::new("g-kit-switch-dis").label("Disabled").disabled(true)),
                )
                .child(
                    row().items_center().gap(px(12.))
                        .child(
                            div().w(px(220.)).child(
                                KitSlider::new(&self.stock_slider).accessibility_label("Stock slider"),
                            ),
                        )
                        .child(
                            div().w(px(220.)).child(
                                KitSlider::new(&self.stock_slider).disabled(true),
                            ),
                        ),
                )
                .child(KitTextarea::new(&self.stock_textarea).h(px(64.)))
                .child(
                    div()
                        .border_1()
                        .border_color(line)
                        .rounded(px(style.frame_radius))
                        .overflow_hidden()
                        .child(
                            KitListItem::new("g-kit-list-1")
                                .selected(true)
                                .px(px(8.))
                                .py(px(6.))
                                .child("Selected list item"),
                        )
                        .child(
                            KitListItem::new("g-kit-list-2")
                                .px(px(8.))
                                .py(px(6.))
                                .child("Plain list item"),
                        )
                        .child(
                            KitListItem::new("g-kit-list-3")
                                .disabled(true)
                                .px(px(8.))
                                .py(px(6.))
                                .child("Disabled list item"),
                        ),
                ),
        );

        scroll_pane("pv-gallery-scroll", &style).child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(natural(buttons))
                .child(natural(containers))
                .child(natural(tabs))
                .child(natural(chrome))
                .child(natural(menus))
                .child(natural(inputs))
                .child(natural(ranges))
                .child(natural(status))
                .child(natural(nav))
                .child(views)
                .child(natural(scrolls))
                .child(natural(disabled_focused))
                .child(natural(kit_stock)),
        )
    }
}

struct PalettePane {
    focus: FocusHandle,
}

dock_panel!(PalettePane, "Palette", "palette");

impl PalettePane {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
        }
    }
}

impl Render for PalettePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let pal = *style.pal(State::NORMAL);
        let line = hsla(rules::frame_line(&style, State::NORMAL));
        let swatches: [(&'static str, Rgba); 13] = [
            ("window", pal.window),
            ("window_text", pal.window_text),
            ("base", pal.base),
            ("alternate_base", pal.alternate_base),
            ("text", pal.text),
            ("button", pal.button),
            ("button_text", pal.button_text),
            ("highlight", pal.highlight),
            ("highlighted_text", pal.highlighted_text),
            ("accent", pal.accent),
            ("placeholder", pal.placeholder),
            ("tooltip_base", pal.tooltip_base),
            ("tooltip_text", pal.tooltip_text),
        ];
        let swatch_rows = swatches.into_iter().map(|(name, c)| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .size(px(14.))
                        .flex_none()
                        .rounded(px(2.))
                        .bg(hsla(c))
                        .border_1()
                        .border_color(line),
                )
                .child(
                    div()
                        .w(px(108.))
                        .flex_none()
                        .text_size(px(11.))
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(muted(&style))
                        .child(color::hex_str(c)),
                )
        });
        let info = |label: &'static str, value: String| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .w(px(118.))
                        .flex_none()
                        .text_size(px(11.))
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(muted(&style))
                        .child(value),
                )
        };
        scroll_pane("palette-scroll", &style)
            .child(natural(
                lw::GroupBox::new("Resolved LaceStyle palette")
                    .child(div().flex().flex_col().gap(px(4.)).children(swatch_rows)),
            ))
            .child(natural(lw::GroupBox::new("Live style values").child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(info(
                        "Modern look",
                        if skin::modern_look(cx) { "on" } else { "off" }.into(),
                    ))
                    .child(info(
                        "Pill tabs",
                        if skin::pill_tabs(cx) { "on" } else { "off" }.into(),
                    ))
                    .child(info(
                        "Pill radius",
                        match skin::pill_radius(cx) {
                            Some(r) => format!("{:.0} px", f32::from(r)),
                            None => "theme default".into(),
                        },
                    ))
                    .child(info(
                        "Font scale",
                        format!("{:.2}", lace_widgets::font_scale(cx)),
                    ))
                    .child(info(
                        "Control height",
                        format!("{:.0} px (scaled)", style.control_height),
                    ))
                    .child(info(
                        "Control radius",
                        format!("{:.0} px", style.control_radius),
                    ))
                    .child(info(
                        "Frame radius",
                        format!("{:.0} px", style.frame_radius),
                    ))
                    .child(info("Focus width", format!("{:.1} px", style.focus_width)))
                    .child(info(
                        "Outline strength",
                        format!("{:.2}", style.outline_strength),
                    ))
                    .child(info(
                        "Scrollbar width",
                        format!("{:.0} px", style.scrollbar_width),
                    ))
                    .child(info(
                        "Scrollbar rest",
                        format!("{:.0} px", style.scrollbar_rest),
                    ))
                    .child(info(
                        "Scrollbar grow",
                        format!("{:.0} ms", style.scrollbar_grow_ms),
                    ))
                    .child(info(
                        "Splitter length",
                        format!("{:.0} px", style.splitter_length),
                    )),
            )))
    }
}

// ---------------------------------------------------------------------------
// The Studio state and history
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum ColorTarget {
    Spec(&'static str),
    Override(String),
}

impl ColorTarget {
    fn key(&self) -> String {
        match self {
            Self::Spec(key) => (*key).to_owned(),
            Self::Override(role) => format!("override.{role}"),
        }
    }

    fn title(&self) -> String {
        match self {
            Self::Spec(key) => format!("Theme · {key}"),
            Self::Override(role) => format!("Role override · {role}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuKind {
    File,
    Edit,
    View,
}

impl MenuKind {
    fn id(self) -> &'static str {
        match self {
            Self::File => "mb-file",
            Self::Edit => "mb-edit",
            Self::View => "mb-view",
        }
    }

    fn menu_id(self) -> &'static str {
        match self {
            Self::File => "menu-file",
            Self::Edit => "menu-edit",
            Self::View => "menu-view",
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum OklchPart {
    Lightness,
    Chroma,
    Hue,
    Alpha,
}

#[derive(Clone, PartialEq)]
struct Snapshot {
    base_spec: ThemeSpec,
    spec: ThemeSpec,
    overrides: BTreeMap<String, Rgba>,
    style: StyleDoc,
    app: AppDoc,
}

/// The floating colour editor popup is laid out over the editor column.
const POPUP_TOP: f32 = 92.0;
const POPUP_LEFT: f32 = 72.0;

const SEED_COLOURS: &[(&str, &str)] = &[
    ("base", "Base (canvas)"),
    ("accent", "Accent"),
    ("text", "Text"),
];

const OPTIONAL_COLOURS: &[(&str, &str)] = &[
    ("surface", "Surface"),
    ("border", "Border"),
    ("focus_border", "Focus border"),
    ("title_bg", "Title strip"),
    ("tooltip_bg", "Tooltip fill"),
    ("tooltip_text", "Tooltip text"),
    ("success", "Success"),
    ("warning", "Warning"),
    ("error", "Error"),
    ("info", "Info"),
    ("sidebar_tab_border", "Sidebar tab edge"),
    ("sidebar_tab_border_active", "Sidebar tab active"),
    ("sidebar_tab_border_hover", "Sidebar tab hover"),
    ("title_rule_focus", "Title rule on focus"),
    ("tab_outline_color", "Tab outline"),
    ("tab_outline_active", "Active tab outline"),
    ("tab_outline_unfocused", "Unfocused tab outline"),
];

// ---------------------------------------------------------------------------
// The Studio app
// ---------------------------------------------------------------------------

struct Studio {
    focus: FocusHandle,
    skin: Rc<GeometryDockSkin>,
    sidebars: Entity<Sidebars>,

    // The document.
    base_spec: ThemeSpec,
    spec: ThemeSpec,
    overrides: BTreeMap<String, Rgba>,
    style: StyleDoc,
    app: AppDoc,
    tokens: Tokens,
    report: OverrideReport,
    override_error: Option<String>,

    // History.
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_key: Option<String>,
    last_time: Instant,

    // Files.
    path: Option<PathBuf>,
    dirty: bool,
    status: SharedString,

    // Menus and the colour popup.
    menu_open: Option<MenuKind>,
    menu_nav: lw::MenuNav,
    menu_hover: lw::MenuHover,
    editing: Option<ColorTarget>,
    hex_input: Entity<InputState>,
    _hex_subscription: Subscription,
}

/// A preset's default splitter, shared by Flagship and Minimal.
fn preset_splitter(s: SplitterStyle, speed: f32, cx: &App) -> SplitterStyle {
    let theme = cx.theme();
    s.thickness(px(3.))
        .grow(Duration::from_secs_f32(0.160 / speed))
        .length(SplitterLength::Percent(1.0))
        .cap(SplitterCap::Rounded)
        .colors(
            SplitterColors::default()
                .idle(theme.colors.background)
                .hovered(theme.colors.primary)
                .dragging(theme.colors.primary),
        )
}

/// A starting colour for an optional theme colour when it is switched on.
fn default_spec_colour(key: &str, tokens: &Tokens) -> Rgba {
    match key {
        "surface" => tokens.panel_bg,
        "border" => tokens.border_color,
        "focus_border" => tokens.focus_border_color,
        "title_bg" => tokens.tab_bg_normal,
        "tooltip_bg" => tokens.tooltip_bg,
        "tooltip_text" => tokens.tooltip_text,
        "success" => tokens.success,
        "warning" => tokens.warning,
        "error" => tokens.error,
        "info" => tokens.info,
        "sidebar_tab_border" => tokens.sidebar_tab_border_normal,
        "sidebar_tab_border_active" => tokens.sidebar_tab_border_active,
        "sidebar_tab_border_hover" => tokens.sidebar_tab_border_hover,
        "title_rule_focus" => tokens.title_focus_border,
        "tab_outline_color" => tokens.tab_border_normal,
        "tab_outline_active" => tokens.tab_border_active,
        "tab_outline_unfocused" => tokens.tab_border_unfocused.unwrap_or(tokens.tab_border_normal),
        _ => tokens.text,
    }
}

/// Contrast checked for a theme colour: text on a background field, or the
/// field itself on the panel.
fn spec_contrast(spec: &ThemeSpec, tokens: &Tokens, key: &str, colour: Rgba) -> f64 {
    match key {
        "base" | "surface" | "title_bg" => color::contrast_ratio(spec.text, colour),
        "tooltip_bg" => color::contrast_ratio(spec.tooltip_text.unwrap_or(spec.text), colour),
        "accent" => color::contrast_ratio(tokens.highlighted_text, colour),
        _ => color::contrast_ratio(colour, tokens.panel_bg),
    }
}

/// Contrast checked for a role override.
fn override_contrast(role: &str, colour: Rgba, tokens: &Tokens) -> f64 {
    match role {
        "background" | "tab_active" | "sidebar" => color::contrast_ratio(tokens.text, colour),
        "accent" | "selection" => color::contrast_ratio(tokens.highlighted_text, colour),
        "popover" => color::contrast_ratio(tokens.text, colour),
        _ => color::contrast_ratio(colour, tokens.panel_bg),
    }
}

/// A small warning badge when contrast misses the theme's text floor.
fn low_contrast_tag(ratio: f64, floor: f64) -> Option<AnyElement> {
    (ratio + 0.005 < floor).then(|| {
        lw::Tag::new(format!("{ratio:.1}:1"))
            .tone(Tone::Danger)
            .into_any_element()
    })
}

/// The swatch + hex button that opens the colour editor.
fn colour_button(
    style: &LaceStyle,
    w: &WeakEntity<Studio>,
    id: String,
    target: ColorTarget,
    colour: Rgba,
) -> impl IntoElement {
    let line = hsla(rules::frame_line(style, State::NORMAL));
    let w = w.clone();
    div()
        .id(format!("swatch-{id}"))
        .flex()
        .items_center()
        .gap(px(5.))
        .px(px(4.))
        .py(px(2.))
        .rounded(px(3.))
        .border_1()
        .border_color(line)
        .cursor_pointer()
        .child(
            div()
                .size(px(14.))
                .flex_none()
                .rounded(px(2.))
                .bg(hsla(colour))
                .border_1()
                .border_color(line),
        )
        .child(div().text_size(px(11.)).child(color::hex_str(colour)))
        .on_click(div_click(&w, move |s: &mut Studio, window, cx| {
            s.open_colour(target.clone(), window, cx)
        }))
}

fn label_cell(label: &'static str) -> Div {
    div()
        .w(px(138.))
        .flex_none()
        .text_size(px(11.))
        .whitespace_nowrap()
        .child(label)
}

fn combo_row(
    w: &WeakEntity<Studio>,
    id: &'static str,
    label: &'static str,
    setting: Setting,
    items: &[&'static str],
    selected: Option<usize>,
    set: impl Fn(&mut Studio, usize, &mut Context<Studio>) + 'static,
) -> impl IntoElement {
    let row = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(label_cell(label))
        .child(
            div().w(px(220.)).child(
                lw::ComboBox::new(id, items.iter().copied())
                    .selected(selected)
                    .on_select(on(w, move |s: &mut Studio, i: usize, _, cx| set(s, i, cx))),
            ),
        );
    setting_tip(format!("tip-{id}"), setting, row)
}

fn switch_row(
    w: &WeakEntity<Studio>,
    id: &'static str,
    label: &'static str,
    setting: Setting,
    checked: bool,
    set: impl Fn(&mut Studio, bool, &mut Context<Studio>) + 'static,
) -> impl IntoElement {
    let row = div().flex().items_center().gap(px(6.)).child(
        lw::Switch::new(id)
            .label(label)
            .checked(checked)
            .on_change(on(w, move |s: &mut Studio, v: bool, _, cx| set(s, v, cx))),
    );
    setting_tip(format!("tip-{id}"), setting, row)
}

#[allow(clippy::too_many_arguments)]
fn spin_row(
    w: &WeakEntity<Studio>,
    id: &'static str,
    label: &'static str,
    setting: Setting,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    decimals: usize,
    set: impl Fn(&mut Studio, f64, &mut Context<Studio>) + 'static,
) -> impl IntoElement {
    let row = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(label_cell(label))
        .child(
            div().w(px(104.)).child(
                lw::SpinBox::new(id, value)
                    .range(min, max)
                    .step(step)
                    .decimals(decimals)
                    .on_change(on(w, move |s: &mut Studio, v: f64, _, cx| set(s, v, cx))),
            ),
        );
    setting_tip(format!("tip-{id}"), setting, row)
}

/// A numeric override row: a checkbox switches the value on or off, and the
/// spinner edits it while on.
#[allow(clippy::too_many_arguments)]
fn optional_number_row(
    style: &LaceStyle,
    w: &WeakEntity<Studio>,
    id: &'static str,
    label: &'static str,
    setting: Setting,
    value: Option<f32>,
    fallback: f32,
    note: &'static str,
    min: f64,
    max: f64,
    step: f64,
    decimals: usize,
    set: impl Fn(&mut Studio, Option<f32>, &mut Context<Studio>) + Clone + 'static,
) -> impl IntoElement {
    let w_check = w.clone();
    let set_check = set.clone();
    let check = lw::CheckBox::new(format!("{id}-on"))
        .checked(value.is_some())
        .on_change(on(&w_check, move |s: &mut Studio, v: CheckState, _, cx| {
            set_check(s, (v == CheckState::Checked).then_some(fallback), cx)
        }));
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(label_cell(label))
        .child(check);
    if let Some(v) = value {
        let w_spin = w.clone();
        row = row.child(div().w(px(104.)).child(
            lw::SpinBox::new(id, f64::from(v))
                .range(min, max)
                .step(step)
                .decimals(decimals)
                .on_change(on(&w_spin, move |s: &mut Studio, v: f64, _, cx| {
                    set(s, Some(v as f32), cx)
                })),
        ));
    } else {
        row = row.child(
            div()
                .text_size(px(11.))
                .text_color(muted(style))
                .child(note),
        );
    }
    setting_tip(format!("tip-{id}"), setting, row)
}

impl Studio {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let loaded = match std::fs::read_to_string(doc::session_path()) {
            Ok(text) => match doc::load_document(&text) {
                Ok(loaded) => loaded,
                Err(error) => {
                    let mut fallback = StudioDoc::default()
                        .into_loaded()
                        .expect("the default document loads");
                    fallback
                        .notes
                        .push(format!("last session ignored: {error}"));
                    fallback
                }
            },
            Err(_) => StudioDoc::default()
                .into_loaded()
                .expect("the default document loads"),
        };
        let base_spec = loaded.spec;
        let spec = loaded.spec;
        let overrides = loaded.overrides;
        let style = loaded.style;
        let app = loaded.app;
        let notes = loaded.notes;
        let tokens = lace_gpui::build(&spec);

        // The dock host and its skin.
        let initial = Self::dock_style_for(&app, cx);
        let (area, skin) =
            GeometryDockSkin::dock_area("lace-theme-studio", None, initial, window, cx);
        skin.set_close_button_visible(true, cx);

        let controls = cx.new(|cx| PreviewControls::new(window, cx));
        let data = cx.new(|cx| PreviewData::new(window, cx));
        let gallery = cx.new(|cx| PreviewGallery::new(window, cx));
        let chart = cx.new(PreviewChart::new);
        let palette = cx.new(PalettePane::new);

        let left = DockLayout::tabs()
            .panel_view(panel_view(controls), cx)
            .panel_view(panel_view(data), cx)
            .panel_view(panel_view(gallery), cx)
            .active_index(0);
        let right = DockLayout::tabs()
            .panel_view(panel_view(chart), cx)
            .active_index(0);
        let center = DockLayout::h_split()
            .child(left, None)
            .child(right, Some(px(300.)));
        let palette_layout = DockLayout::tabs()
            .panel_view(panel_view(palette.clone()), cx)
            .active_index(0);
        area.update(cx, |area, cx| {
            area.set_center(center, window, cx);
            area.set_dock(DockPlacement::Right, palette_layout, window, cx);
            area.set_dock_size(DockPlacement::Right, px(260.), window, cx);
        });

        let palette_id = PanelId::from(palette.entity_id());
        let skin_for_sidebars = skin.clone();
        let sidebars = cx.new(|cx| {
            let mut sidebars = Sidebars::new(area.clone(), &skin_for_sidebars, cx);
            sidebars.key(palette_id, "palette");
            sidebars.pinnable(&palette, Some(lucide("palette")));
            sidebars
        });
        sidebars.update(cx, |sidebars, cx| {
            sidebars.pin(palette_id, None, window, cx);
        });

        let hex_input = cx.new(|cx| InputState::new(window, cx).placeholder("#rrggbb"));
        let hex_subscription = cx.subscribe(
            &hex_input,
            |this: &mut Studio, _input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.on_hex_typed(cx);
                }
            },
        );

        let status = if notes.is_empty() {
            format!("Loaded {} · edits apply live", spec.name)
        } else {
            format!("{} · {}", spec.name, notes.join("; "))
        };

        let mut studio = Self {
            focus: cx.focus_handle(),
            skin,
            sidebars,
            base_spec,
            spec,
            overrides,
            style,
            app,
            tokens,
            report: OverrideReport::default(),
            override_error: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_key: None,
            last_time: Instant::now(),
            path: None,
            dirty: false,
            status: status.into(),
            menu_open: None,
            menu_nav: lw::MenuNav::new(),
            menu_hover: lw::MenuHover::default(),
            editing: None,
            hex_input,
            _hex_subscription: hex_subscription,
        };
        studio.apply_all(cx);
        studio.focus.focus(window, cx);
        studio
    }

    fn apply_all(&mut self, cx: &mut App) {
        skin::set_modern_look(self.app.modern_look, cx);
        skin::set_pill_tabs(self.app.pill_tabs, cx);
        skin::set_pill_radius(self.app.pill_radius.map(px), cx);
        lace_widgets::set_font_scale(self.style.font_scale, cx);
        let overrides = match doc::theme_overrides(&self.overrides) {
            Ok(overrides) => {
                self.override_error = None;
                overrides
            }
            Err(error) => {
                self.override_error = Some(error);
                lace_gpui::overrides::ThemeOverrides::default()
            }
        };
        let published = skin::apply_overrides_styled(
            &self.spec,
            &overrides,
            WidgetStyle::from(self.app.widget_style),
            cx,
        );
        let mut lace = LaceStyle::new(&published.spec, &published.tokens);
        self.style.apply_to(&mut lace);
        lace.pill_tabs = self.app.pill_tabs;
        lace.pill_radius = self.app.pill_radius;
        lace_widgets::install(lace, cx);
        self.tokens = published.tokens;
        self.report = published.report;

        let dock = Self::dock_style_for(&self.app, cx);
        self.skin.set_style(dock, cx);
        let focus_mode = SidebarFocus::from(self.app.sidebar_focus);
        self.sidebars.update(cx, |sidebars, cx| {
            sidebars.set_focus_behavior(focus_mode, cx);
        });
        cx.refresh_windows();
    }

    fn dock_style_for(app: &AppDoc, cx: &App) -> DockGeometryStyle {
        let theme = cx.theme();
        let radius_lg = f32::from(theme.radius_lg);
        match app.dock_preset {
            DockPreset::Flagship => DockGeometryStyle::new()
                .gap(px(app.dock.gap.unwrap_or(7.)))
                .gap_outer(px(app.dock.gap_outer.unwrap_or(6.)))
                .panel_radius(px(app.dock.panel_radius.unwrap_or(radius_lg)))
                .outline(OutlineStyle::themed(px(1.)))
                .splitter(|s| preset_splitter(s, 1.10, cx)),
            DockPreset::Minimal => DockGeometryStyle::new()
                .gap(px(app.dock.gap.unwrap_or(4.)))
                .gap_outer(px(app.dock.gap_outer.unwrap_or(0.)))
                .panel_radius(px(app.dock.panel_radius.unwrap_or(0.)))
                .splitter(|s| preset_splitter(s, 1.33, cx)),
            DockPreset::Stock => {
                let mut style = DockGeometryStyle::default();
                if let Some(v) = app.dock.gap {
                    style = style.gap(px(v));
                }
                if let Some(v) = app.dock.gap_outer {
                    style = style.gap_outer(px(v));
                }
                if let Some(v) = app.dock.panel_radius {
                    style = style.panel_radius(px(v));
                }
                style
            }
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            base_spec: self.base_spec,
            spec: self.spec,
            overrides: self.overrides.clone(),
            style: self.style.clone(),
            app: self.app.clone(),
        }
    }

    /// Change the document, record one undo step for a burst of the same
    /// edit key, reapply, autosave and repaint.
    fn edit(&mut self, key: &str, cx: &mut Context<Self>, f: impl FnOnce(&mut Self)) {
        let before = self.snapshot();
        f(self);
        if self.snapshot() == before {
            return;
        }
        let coalesce = self.last_key.as_deref() == Some(key)
            && self.last_time.elapsed() < Duration::from_millis(650);
        if !coalesce {
            if self.undo.len() >= 128 {
                self.undo.remove(0);
            }
            self.undo.push(before);
        }
        self.redo.clear();
        self.last_key = Some(key.to_owned());
        self.last_time = Instant::now();
        self.dirty = true;
        self.apply_all(cx);
        self.persist_session();
        cx.notify();
    }

    fn restore_snapshot(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        self.base_spec = snapshot.base_spec;
        self.spec = snapshot.spec;
        self.overrides = snapshot.overrides;
        self.style = snapshot.style;
        self.app = snapshot.app;
        self.dirty = true;
        self.last_key = None;
        self.apply_all(cx);
        self.persist_session();
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(previous) = self.undo.pop() else {
            return;
        };
        let current = self.snapshot();
        self.redo.push(current);
        self.restore_snapshot(previous, cx);
        self.status = "Undo".into();
        cx.notify();
    }

    fn redo(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.redo.pop() else {
            return;
        };
        let current = self.snapshot();
        self.undo.push(current);
        self.restore_snapshot(next, cx);
        self.status = "Redo".into();
        cx.notify();
    }

    fn persist_session(&self) {
        let path = doc::session_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let json = StudioDoc::from_state(
            &self.spec,
            &self.overrides,
            self.style.clone(),
            self.app.clone(),
        )
        .to_pretty_json();
        let _ = std::fs::write(path, json);
    }

    fn document(&self) -> StudioDoc {
        StudioDoc::from_state(
            &self.spec,
            &self.overrides,
            self.style.clone(),
            self.app.clone(),
        )
    }

    // -- file actions -------------------------------------------------------

    fn start_dir(&self) -> PathBuf {
        if let Some(parent) = self.path.as_ref().and_then(|p| p.parent())
            && parent.exists()
        {
            return parent.to_path_buf();
        }
        let config = doc::config_dir();
        if config.exists() {
            return config;
        }
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    }

    fn suggested_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{}.studio.json", self.spec.name))
    }

    fn new_from_theme(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(theme) = lace_gpui::themes::by_name(name).copied() else {
            self.status = format!("Unknown built-in theme: {name}").into();
            cx.notify();
            return;
        };
        self.base_spec = theme;
        self.spec = theme;
        self.overrides.clear();
        self.style = StyleDoc::default();
        self.app = AppDoc::default();
        self.path = None;
        self.dirty = false;
        self.undo.clear();
        self.redo.clear();
        self.last_key = None;
        self.editing = None;
        self.apply_all(cx);
        self.persist_session();
        self.status = format!("New studio theme from {name}").into();
        cx.notify();
    }

    fn choose_base(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(theme) = lace_gpui::themes::by_name(name).copied() else {
            return;
        };
        self.edit("base", cx, |s| {
            s.base_spec = theme;
            s.spec = theme;
            s.overrides.clear();
        });
        self.status = format!("Base theme: {name}").into();
        cx.notify();
    }

    fn revert_to_base(&mut self, cx: &mut Context<Self>) {
        let base = self.base_spec;
        self.edit("action.revert", cx, |s| {
            s.spec = base;
            s.overrides.clear();
        });
        self.status = format!("Reverted to base theme {}", self.base_spec.name).into();
        cx.notify();
    }

    fn reset_overrides(&mut self, cx: &mut Context<Self>) {
        self.edit("action.reset_overrides", cx, |s| s.overrides.clear());
        self.status = "Role overrides reset".into();
        cx.notify();
    }

    fn reset_style(&mut self, cx: &mut Context<Self>) {
        let base = self.base_spec;
        self.edit("action.reset_style", cx, |s| {
            s.style = StyleDoc::default();
            s.spec.control_radius = base.control_radius;
            s.spec.button_radius = base.button_radius;
            s.spec.frame_radius = base.frame_radius;
            s.spec.corner_radius = base.corner_radius;
            s.spec.tab_radius = base.tab_radius;
            s.spec.border_width = base.border_width;
            s.spec.outline_strength = base.outline_strength;
            s.spec.focus_width = base.focus_width;
            s.spec.title_height = base.title_height;
            s.spec.title_rule = base.title_rule;
            s.spec.tab_outline = base.tab_outline;
            s.spec.tab_indicator_width = base.tab_indicator_width;
            s.spec.sidebar_tab_outline = base.sidebar_tab_outline;
        });
        self.status = "Style / geometry reset".into();
        cx.notify();
    }

    fn reset_palette(&mut self, cx: &mut Context<Self>) {
        let base = self.base_spec;
        self.edit("action.reset_palette", cx, |s| {
            doc::copy_colours(&base, &mut s.spec);
        });
        self.status = "Palette colours reset to the base theme".into();
        cx.notify();
    }

    fn reset_app(&mut self, cx: &mut Context<Self>) {
        self.edit("action.reset_app", cx, |s| s.app = AppDoc::default());
        self.status = "App profile reset".into();
        cx.notify();
    }

    fn reset_all(&mut self, cx: &mut Context<Self>) {
        let base = self.base_spec;
        self.edit("action.reset_all", cx, |s| {
            s.spec = base;
            s.overrides.clear();
            s.style = StyleDoc::default();
            s.app = AppDoc::default();
        });
        self.status = "Reset to the base theme defaults".into();
        cx.notify();
    }

    fn open_dialog(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open a studio or theme JSON file".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |studio, cx| match result {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        studio.load_file(path, cx);
                    }
                }
                Ok(Ok(None)) => {
                    studio.status = "Open cancelled".into();
                    cx.notify();
                }
                Ok(Err(error)) => {
                    studio.status = format!("Open failed: {error}").into();
                    cx.notify();
                }
                Err(_) => {
                    studio.status = "Open failed: dialog closed".into();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn load_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                self.status = format!("Open failed: {error}").into();
                cx.notify();
                return;
            }
        };
        match doc::load_document(&text) {
            Ok(loaded) => {
                self.base_spec = loaded.spec;
                self.spec = loaded.spec;
                self.overrides = loaded.overrides;
                self.style = loaded.style;
                self.app = loaded.app;
                self.path = Some(path.clone());
                self.dirty = false;
                self.undo.clear();
                self.redo.clear();
                self.last_key = None;
                self.editing = None;
                self.apply_all(cx);
                self.persist_session();
                let notes = if loaded.notes.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", loaded.notes.join("; "))
                };
                self.status = format!("Opened {}{notes}", path.display()).into();
                cx.notify();
            }
            Err(error) => {
                self.status = format!("Open failed: {error}").into();
                cx.notify();
            }
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.path.clone() {
            self.save_to(path, cx);
        } else {
            self.save_as_dialog(cx);
        }
    }

    fn save_as_dialog(&mut self, cx: &mut Context<Self>) {
        let directory = self.start_dir();
        let suggested = self.suggested_name();
        let rx = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |studio, cx| match result {
                Ok(Ok(Some(path))) => studio.save_to(path, cx),
                Ok(Ok(None)) => {
                    studio.status = "Save As cancelled".into();
                    cx.notify();
                }
                Ok(Err(error)) => {
                    studio.status = format!("Save As failed: {error}").into();
                    cx.notify();
                }
                Err(_) => {
                    studio.status = "Save As failed: dialog closed".into();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn save_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let json = self.document().to_pretty_json();
        match std::fs::write(&path, json) {
            Ok(()) => {
                self.path = Some(path.clone());
                self.dirty = false;
                self.persist_session();
                self.status = format!("Saved {}", path.display()).into();
            }
            Err(error) => {
                self.status = format!("Save failed: {error}").into();
            }
        }
        cx.notify();
    }

    fn export_palette_dialog(&mut self, cx: &mut Context<Self>) {
        let directory = self.start_dir();
        let suggested = format!("{}.theme.json", self.spec.name);
        let rx = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |studio, cx| match result {
                Ok(Ok(Some(path))) => {
                    let palette = studio.document().palette_json();
                    match std::fs::write(&path, palette) {
                        Ok(()) => {
                            studio.status =
                                format!("Exported palette-only theme {}", path.display()).into();
                        }
                        Err(error) => {
                            studio.status = format!("Export failed: {error}").into();
                        }
                    }
                    cx.notify();
                }
                Ok(Ok(None)) => {
                    studio.status = "Export cancelled".into();
                    cx.notify();
                }
                Ok(Err(error)) => {
                    studio.status = format!("Export failed: {error}").into();
                    cx.notify();
                }
                Err(_) => {
                    studio.status = "Export failed: dialog closed".into();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // -- colour editor ------------------------------------------------------

    fn current_colour(&self, target: &ColorTarget) -> Option<Rgba> {
        match target {
            ColorTarget::Spec(key) => doc::spec_colour(&self.spec, key),
            ColorTarget::Override(role) => self.overrides.get(role).copied(),
        }
    }

    fn set_colour_value(&mut self, target: &ColorTarget, colour: Rgba, cx: &mut Context<Self>) {
        let key = format!("colour.{}", target.key());
        match target {
            ColorTarget::Spec(field) => self.edit(&key, cx, |s| {
                doc::set_spec_colour(&mut s.spec, field, Some(colour))
            }),
            ColorTarget::Override(role) => self.edit(&key, cx, |s| {
                s.overrides.insert(role.clone(), colour);
            }),
        }
    }

    fn sync_hex_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.editing.clone() else {
            return;
        };
        let Some(colour) = self.current_colour(&target) else {
            return;
        };
        let text = color::hex_str(colour);
        self.hex_input.update(cx, |state, cx| {
            if state.value() != text {
                state.set_value(text, window, cx);
            }
        });
    }

    fn open_colour(&mut self, target: ColorTarget, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = Some(target);
        self.menu_open = None;
        self.sync_hex_input(window, cx);
        self.hex_input.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    fn close_colour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn on_hex_typed(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.editing.clone() else {
            return;
        };
        let text = self.hex_input.read(cx).value().to_string();
        if let Some(colour) = doc::parse_hex(&text)
            && self.current_colour(&target) != Some(colour)
        {
            self.set_colour_value(&target, colour, cx);
        }
    }

    fn set_oklch_part(
        &mut self,
        part: OklchPart,
        value: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.editing.clone() else {
            return;
        };
        let Some(colour) = self.current_colour(&target) else {
            return;
        };
        let (mut l, mut c, mut h) = color::to_oklch(colour);
        let mut a = colour[3];
        match part {
            OklchPart::Lightness => l = value,
            OklchPart::Chroma => c = value,
            OklchPart::Hue => h = value,
            OklchPart::Alpha => a = value.round().clamp(0.0, 255.0) as u8,
        }
        let next = color::from_oklch_a(l.clamp(0.0, 1.0), c.max(0.0), h.rem_euclid(360.0), a);
        if Some(next) != self.current_colour(&target) {
            self.set_colour_value(&target, next, cx);
            self.sync_hex_input(window, cx);
        }
    }

    // -- menus --------------------------------------------------------------

    fn entries_for(&self, kind: MenuKind) -> Vec<lw::MenuEntry> {
        match kind {
            MenuKind::File => {
                let themes = THEMES
                    .iter()
                    .map(|t| lw::MenuEntry::action(lw::MenuAction::new(t.name)))
                    .collect();
                vec![
                    lw::MenuEntry::submenu(lw::MenuAction::new("New from built-in theme"), themes),
                    lw::MenuEntry::Separator,
                    lw::MenuEntry::action(lw::MenuAction::new("Open…").shortcut("Ctrl+O")),
                    lw::MenuEntry::Separator,
                    lw::MenuEntry::action(lw::MenuAction::new("Save").shortcut("Ctrl+S")),
                    lw::MenuEntry::action(lw::MenuAction::new("Save As…")),
                    lw::MenuEntry::Separator,
                    lw::MenuEntry::action(lw::MenuAction::new(
                        "Export palette-only theme JSON…",
                    )),
                ]
            }
            MenuKind::Edit => vec![
                lw::MenuEntry::action(
                    lw::MenuAction::new("Undo")
                        .shortcut("Ctrl+Z")
                        .disabled(self.undo.is_empty()),
                ),
                lw::MenuEntry::action(
                    lw::MenuAction::new("Redo")
                        .shortcut("Ctrl+Y")
                        .disabled(self.redo.is_empty()),
                ),
                lw::MenuEntry::Separator,
                lw::MenuEntry::action(lw::MenuAction::new("Revert to base theme")),
                lw::MenuEntry::action(lw::MenuAction::new("Reset overrides")),
                lw::MenuEntry::action(lw::MenuAction::new("Reset style / geometry")),
                lw::MenuEntry::action(lw::MenuAction::new("Reset app profile")),
            ],
            MenuKind::View => {
                let preset = self.app.dock_preset;
                vec![
                    lw::MenuEntry::action(
                        lw::MenuAction::new("Modern look").checked(self.app.modern_look),
                    ),
                    lw::MenuEntry::action(
                        lw::MenuAction::new("Pill tabs").checked(self.app.pill_tabs),
                    ),
                    lw::MenuEntry::action(
                        lw::MenuAction::new("Lace-style gpui-kit widgets (LaceBase)")
                            .checked(matches!(self.app.widget_style, WidgetStyleDoc::LaceBase)),
                    ),
                    lw::MenuEntry::Separator,
                    lw::MenuEntry::action(
                        lw::MenuAction::new("Dock preset: Flagship")
                            .radio(preset == DockPreset::Flagship),
                    ),
                    lw::MenuEntry::action(
                        lw::MenuAction::new("Dock preset: Minimal")
                            .radio(preset == DockPreset::Minimal),
                    ),
                    lw::MenuEntry::action(
                        lw::MenuAction::new("Dock preset: Stock")
                            .radio(preset == DockPreset::Stock),
                    ),
                ]
            }
        }
    }

    fn toggle_menu(&mut self, kind: MenuKind, cx: &mut Context<Self>) {
        if self.menu_open == Some(kind) {
            self.menu_open = None;
        } else {
            self.menu_open = Some(kind);
            let entries = self.entries_for(kind);
            self.menu_nav = lw::MenuNav::first(&entries);
            self.menu_hover.cancel();
            self.editing = None;
        }
        cx.notify();
    }

    fn menu_activate(
        &mut self,
        kind: MenuKind,
        entries: &[lw::MenuEntry],
        path: &[usize],
        cx: &mut Context<Self>,
    ) {
        if matches!(
            lw::entry_at(entries, path),
            Some(lw::MenuEntry::Submenu(..))
        ) {
            self.menu_nav.open(entries, path);
            cx.notify();
            return;
        }
        self.menu_open = None;
        self.menu_nav = lw::MenuNav::new();
        self.run_action(kind, path, cx);
    }

    fn run_action(&mut self, kind: MenuKind, path: &[usize], cx: &mut Context<Self>) {
        match (kind, path) {
            (MenuKind::File, [0, i]) => {
                if let Some(theme) = THEMES.get(*i) {
                    self.new_from_theme(theme.name, cx);
                }
            }
            (MenuKind::File, [2]) => self.open_dialog(cx),
            (MenuKind::File, [4]) => self.save(cx),
            (MenuKind::File, [5]) => self.save_as_dialog(cx),
            (MenuKind::File, [7]) => self.export_palette_dialog(cx),
            (MenuKind::Edit, [0]) => self.undo(cx),
            (MenuKind::Edit, [1]) => self.redo(cx),
            (MenuKind::Edit, [3]) => self.revert_to_base(cx),
            (MenuKind::Edit, [4]) => self.reset_overrides(cx),
            (MenuKind::Edit, [5]) => self.reset_style(cx),
            (MenuKind::Edit, [6]) => self.reset_app(cx),
            (MenuKind::View, [0]) => {
                let next = !self.app.modern_look;
                self.edit("app.modern_look", cx, |s| s.app.modern_look = next);
            }
            (MenuKind::View, [1]) => {
                let next = !self.app.pill_tabs;
                self.edit("app.pill_tabs", cx, |s| s.app.pill_tabs = next);
            }
            (MenuKind::View, [2]) => {
                let next = if matches!(self.app.widget_style, WidgetStyleDoc::LaceBase) {
                    WidgetStyleDoc::Theme
                } else {
                    WidgetStyleDoc::LaceBase
                };
                self.edit("app.widget_style", cx, |s| s.app.widget_style = next);
            }
            (MenuKind::View, [i @ 4..=6]) => {
                let preset = DockPreset::ALL[i - 4];
                self.edit("app.dock_preset", cx, |s| s.app.dock_preset = preset);
            }
            _ => {}
        }
    }

    // -- editor rendering ---------------------------------------------------

    fn editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let spec = self.spec;
        let tokens = self.tokens.clone();
        let ratio = contrast_target(Role::Text, spec.contrast);

        // Base theme section.
        let base_index = THEMES.iter().position(|t| t.name == self.base_spec.name);
        let path_line = match &self.path {
            Some(path) => format!("{}{}", path.display(), if self.dirty { " *" } else { "" }),
            None => format!("unsaved{}", if self.dirty { " *" } else { "" }),
        };
        let base_section = lw::CollapsibleGroupBox::new("sec-base", "Base theme")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(combo_row(
                        &w,
                        "ed-base",
                        "Start from",
                        Setting::BaseFrom,
                        &THEMES.iter().map(|t| t.name).collect::<Vec<_>>(),
                        base_index,
                        |s, i, cx| {
                            if let Some(theme) = THEMES.get(i) {
                                s.choose_base(theme.name, cx);
                            }
                        },
                    ))
                    .child(
                        row()
                            .child(setting_tip(
                                "tip-ed-revert",
                                Setting::BaseRevert,
                                lw::PushButton::new("ed-revert", "Revert to base theme")
                                    .on_click(tap(&w, |s, _, cx| s.revert_to_base(cx))),
                            ))
                            .child(setting_tip(
                                "tip-ed-reset-all",
                                Setting::BaseResetAll,
                                lw::PushButton::new("ed-reset-all", "Reset all")
                                    .on_click(tap(&w, |s, _, cx| s.reset_all(cx))),
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(muted(&style))
                            .child(format!("{} · {}", spec.name, path_line)),
                    ),
            );

        // Palette section.
        let mut palette_col = div().flex().flex_col().gap(px(4.));
        palette_col = palette_col.child(
            div()
                .text_size(px(11.))
                .text_color(muted(&style))
                .child("Seeds — required colours of the theme spec"),
        );
        for &(key, label) in SEED_COLOURS {
            let Some(c) = doc::spec_colour(&spec, key) else {
                continue;
            };
            let ratio_now = spec_contrast(&spec, &tokens, key, c);
            let mut r = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(label_cell(label))
                .child(colour_button(
                    &style,
                    &w,
                    key.to_owned(),
                    ColorTarget::Spec(key),
                    c,
                ));
            if let Some(tag) = low_contrast_tag(ratio_now, ratio) {
                r = r.child(tag);
            }
            let setting =
                help::spec_colour(key).expect("every seed colour has a tooltip setting");
            palette_col = palette_col.child(setting_tip(
                format!("tip-colour-{key}"),
                setting,
                r,
            ));
        }
        palette_col = palette_col.child(
            div()
                .mt(px(4.))
                .text_size(px(11.))
                .text_color(muted(&style))
                .child("Optional colours — untick to follow the theme's derivation"),
        );
        for &(key, label) in OPTIONAL_COLOURS {
            let value = doc::spec_colour(&spec, key);
            let fallback = default_spec_colour(key, &tokens);
            let check = lw::CheckBox::new(format!("ed-set-{key}"))
                .checked(value.is_some())
                .on_change(on(&w, move |s: &mut Studio, v: CheckState, _, cx| {
                    let on = v == CheckState::Checked;
                    s.edit(&format!("spec.{key}"), cx, |s| {
                        if on {
                            let c = doc::spec_colour(&s.spec, key).unwrap_or(fallback);
                            doc::set_spec_colour(&mut s.spec, key, Some(c));
                        } else {
                            doc::set_spec_colour(&mut s.spec, key, None);
                        }
                    });
                }));
            let mut r = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .child(label_cell(label))
                .child(check);
            if let Some(c) = value {
                r = r.child(colour_button(
                    &style,
                    &w,
                    key.to_owned(),
                    ColorTarget::Spec(key),
                    c,
                ));
                if let Some(tag) = low_contrast_tag(spec_contrast(&spec, &tokens, key, c), ratio) {
                    r = r.child(tag);
                }
            } else {
                r = r.child(
                    div()
                        .text_size(px(11.))
                        .text_color(muted(&style))
                        .child("auto"),
                );
            }
            let setting =
                help::spec_colour(key).expect("every optional colour has a tooltip setting");
            palette_col = palette_col.child(setting_tip(
                format!("tip-colour-{key}"),
                setting,
                r,
            ));
        }
        palette_col = palette_col.child(
            row().child(setting_tip(
                "tip-ed-reset-palette",
                Setting::PaletteReset,
                lw::PushButton::new("ed-reset-palette", "Reset palette colours")
                    .on_click(tap(&w, |s, _, cx| s.reset_palette(cx))),
            )),
        );
        let palette_section =
            lw::CollapsibleGroupBox::new("sec-palette", "Palette · ThemeSpec colours")
                .child(palette_col);

        // Derivation section.
        let is_light = match spec.is_light {
            Rel::Auto => 0,
            Rel::Light => 1,
            Rel::Dark => 2,
        };
        let contrast_ix = match spec.contrast {
            Contrast::Low => 0,
            Contrast::Normal => 1,
            Contrast::High => 2,
        };
        let depth_ix = match spec.depth {
            Depth::Flat => 0,
            Depth::Subtle => 1,
            Depth::Raised => 2,
        };
        let selection_ix = match spec.selection {
            Selection::Solid => 0,
            Selection::Tint => 1,
        };
        let scrollbar_ix = match spec.scrollbar {
            Scrollbar::Thin => 0,
            Scrollbar::Expanding => 1,
            Scrollbar::Fusion => 2,
        };
        let title_ix = match spec.title_mode {
            TitleMode::Darker => 0,
            TitleMode::Lighter => 1,
        };
        let hover_ix = match spec.hover_mode {
            HoverMode::Darker => 0,
            HoverMode::Lighter => 1,
        };
        let tab_indicator_ix = match spec.tab_indicator {
            TabIndicator::None => 0,
            TabIndicator::Top => 1,
            TabIndicator::Bottom => 2,
        };
        let sidebar_flat_ix = match spec.sidebar_tab_flat {
            SideTabFlat::All => 0,
            SideTabFlat::None => 1,
            SideTabFlat::Outward => 2,
            SideTabFlat::Inward => 3,
        };
        let derivation_section = lw::CollapsibleGroupBox::new("sec-derive", "ThemeSpec derivation")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(combo_row(
                        &w,
                        "ed-light",
                        "Light / dark",
                        Setting::SpecIsLight,
                        &["Auto", "Light", "Dark"],
                        Some(is_light),
                        |s, i, cx| {
                            let v = [Rel::Auto, Rel::Light, Rel::Dark][i.min(2)];
                            s.edit("spec.is_light", cx, |s| s.spec.is_light = v);
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-contrast",
                        "Contrast",
                        Setting::SpecContrast,
                        &["Low", "Normal", "High"],
                        Some(contrast_ix),
                        |s, i, cx| {
                            let v = [Contrast::Low, Contrast::Normal, Contrast::High][i.min(2)];
                            s.edit("spec.contrast", cx, |s| s.spec.contrast = v);
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-depth",
                        "Depth",
                        Setting::SpecDepth,
                        &["Flat", "Subtle", "Raised"],
                        Some(depth_ix),
                        |s, i, cx| {
                            let v = [Depth::Flat, Depth::Subtle, Depth::Raised][i.min(2)];
                            s.edit("spec.depth", cx, |s| s.spec.depth = v);
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-selection",
                        "Selection",
                        Setting::SpecSelection,
                        &["Solid", "Tint"],
                        Some(selection_ix),
                        |s, i, cx| {
                            let v = if i == 0 {
                                Selection::Solid
                            } else {
                                Selection::Tint
                            };
                            s.edit("spec.selection", cx, |s| s.spec.selection = v);
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-scrollbar",
                        "Scrollbar look",
                        Setting::SpecScrollbar,
                        &["Thin", "Expanding", "Fusion"],
                        Some(scrollbar_ix),
                        |s, i, cx| {
                            let v = [Scrollbar::Thin, Scrollbar::Expanding, Scrollbar::Fusion]
                                [i.min(2)];
                            s.edit("spec.scrollbar", cx, |s| s.spec.scrollbar = v);
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-title",
                        "Title mode",
                        Setting::SpecTitleMode,
                        &["Darker", "Lighter"],
                        Some(title_ix),
                        |s, i, cx| {
                            let v = if i == 0 {
                                TitleMode::Darker
                            } else {
                                TitleMode::Lighter
                            };
                            s.edit("spec.title_mode", cx, |s| s.spec.title_mode = v);
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-hover",
                        "Hover mode",
                        Setting::SpecHoverMode,
                        &["Darker", "Lighter"],
                        Some(hover_ix),
                        |s, i, cx| {
                            let v = if i == 0 {
                                HoverMode::Darker
                            } else {
                                HoverMode::Lighter
                            };
                            s.edit("spec.hover_mode", cx, |s| s.spec.hover_mode = v);
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-indicator",
                        "Tab indicator",
                        Setting::SpecTabIndicator,
                        &["None", "Top", "Bottom"],
                        Some(tab_indicator_ix),
                        |s, i, cx| {
                            let v = [TabIndicator::None, TabIndicator::Top, TabIndicator::Bottom]
                                [i.min(2)];
                            s.edit("spec.tab_indicator", cx, |s| s.spec.tab_indicator = v);
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-sideflat",
                        "Sidebar flat edge",
                        Setting::SpecSidebarTabFlat,
                        &["All", "None", "Outward", "Inward"],
                        Some(sidebar_flat_ix),
                        |s, i, cx| {
                            let v = [
                                SideTabFlat::All,
                                SideTabFlat::None,
                                SideTabFlat::Outward,
                                SideTabFlat::Inward,
                            ][i.min(3)];
                            s.edit("spec.sidebar_tab_flat", cx, |s| s.spec.sidebar_tab_flat = v);
                        },
                    ))
                    .child(switch_row(
                        &w,
                        "ed-tint",
                        "Keep hue tint",
                        Setting::SpecKeepTint,
                        spec.keep_tint,
                        |s, v, cx| {
                            s.edit("spec.keep_tint", cx, |s| s.spec.keep_tint = v);
                        },
                    ))
                    .child(switch_row(
                        &w,
                        "ed-dimming",
                        "Tab dimming",
                        Setting::SpecTabDimming,
                        spec.tab_dimming,
                        |s, v, cx| {
                            s.edit("spec.tab_dimming", cx, |s| s.spec.tab_dimming = v);
                        },
                    ))
                    .child(switch_row(
                        &w,
                        "ed-below",
                        "Frame below title",
                        Setting::SpecBorderBelowTitle,
                        spec.border_below_title,
                        |s, v, cx| {
                            s.edit("spec.border_below_title", cx, |s| {
                                s.spec.border_below_title = v
                            });
                        },
                    ))
                    .child(setting_tip(
                        "tip-ed-reset-theme-fields",
                        Setting::SpecResetTheme,
                        lw::PushButton::new("ed-reset-theme-fields", "Reset theme spec to base")
                            .on_click(tap(&w, |s, _, cx| {
                                let base = s.base_spec;
                                s.edit("action.reset_theme", cx, |s| {
                                    s.spec = base;
                                });
                            })),
                    )),
            );

        // Style / geometry section.
        let button_radius_auto = format!("{:.0}", spec.control_radius);
        let frame_radius_auto = format!("{:.0}", spec.control_radius);
        let style_section = lw::CollapsibleGroupBox::new("sec-style", "Style / geometry")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(spin_row(
                        &w,
                        "ed-control-r",
                        "Control radius",
                        Setting::SpecControlRadius,
                        spec.control_radius,
                        0.,
                        24.,
                        1.,
                        0,
                        |s, v, cx| {
                            s.edit("spec.control_radius", cx, |s| s.spec.control_radius = v);
                        },
                    ))
                    .child(optional_number_row(
                        &style,
                        &w,
                        "ed-button-r",
                        "Button radius",
                        Setting::SpecButtonRadius,
                        spec.button_radius.map(|v| v as f32),
                        spec.control_radius as f32,
                        "follows control radius",
                        0.,
                        24.,
                        1.,
                        0,
                        |s, v, cx| {
                            s.edit("spec.button_radius", cx, |s| {
                                s.spec.button_radius = v.map(f64::from)
                            });
                        },
                    ))
                    .child(optional_number_row(
                        &style,
                        &w,
                        "ed-frame-r",
                        "Frame radius",
                        Setting::SpecFrameRadius,
                        spec.frame_radius.map(|v| v as f32),
                        spec.control_radius as f32,
                        "follows control radius",
                        0.,
                        24.,
                        1.,
                        0,
                        |s, v, cx| {
                            s.edit("spec.frame_radius", cx, |s| {
                                s.spec.frame_radius = v.map(f64::from)
                            });
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-corner-r",
                        "Card radius",
                        Setting::SpecCornerRadius,
                        spec.corner_radius,
                        0.,
                        24.,
                        1.,
                        0,
                        |s, v, cx| {
                            s.edit("spec.corner_radius", cx, |s| s.spec.corner_radius = v);
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-tab-r",
                        "Tab radius",
                        Setting::SpecTabRadius,
                        spec.tab_radius,
                        0.,
                        24.,
                        1.,
                        0,
                        |s, v, cx| {
                            s.edit("spec.tab_radius", cx, |s| s.spec.tab_radius = v);
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-border-w",
                        "Border width",
                        Setting::SpecBorderWidth,
                        spec.border_width,
                        0.,
                        6.,
                        0.5,
                        1,
                        |s, v, cx| {
                            s.edit("spec.border_width", cx, |s| s.spec.border_width = v);
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-outline",
                        "Outline strength",
                        Setting::SpecOutlineStrength,
                        spec.outline_strength,
                        0.,
                        1.,
                        0.02,
                        2,
                        |s, v, cx| {
                            s.edit("spec.outline_strength", cx, |s| s.spec.outline_strength = v);
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-focus-w",
                        "Focus width",
                        Setting::SpecFocusWidth,
                        spec.focus_width,
                        0.,
                        8.,
                        0.5,
                        1,
                        |s, v, cx| {
                            s.edit("spec.focus_width", cx, |s| s.spec.focus_width = v);
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-title-h",
                        "Title height",
                        Setting::SpecTitleHeight,
                        spec.title_height,
                        16.,
                        60.,
                        2.,
                        0,
                        |s, v, cx| {
                            s.edit("spec.title_height", cx, |s| s.spec.title_height = v);
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-title-rule",
                        "Title rule",
                        Setting::SpecTitleRule,
                        spec.title_rule,
                        0.,
                        6.,
                        0.5,
                        1,
                        |s, v, cx| {
                            s.edit("spec.title_rule", cx, |s| s.spec.title_rule = v);
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-tab-outline",
                        "Tab outline",
                        Setting::SpecTabOutline,
                        spec.tab_outline,
                        0.,
                        6.,
                        0.5,
                        1,
                        |s, v, cx| {
                            s.edit("spec.tab_outline", cx, |s| s.spec.tab_outline = v);
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-indicator-w",
                        "Indicator width",
                        Setting::SpecTabIndicatorWidth,
                        spec.tab_indicator_width,
                        0.,
                        6.,
                        0.5,
                        1,
                        |s, v, cx| {
                            s.edit("spec.tab_indicator_width", cx, |s| {
                                s.spec.tab_indicator_width = v
                            });
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-side-outline",
                        "Sidebar outline",
                        Setting::SpecSidebarTabOutline,
                        spec.sidebar_tab_outline,
                        0.,
                        6.,
                        0.5,
                        1,
                        |s, v, cx| {
                            s.edit("spec.sidebar_tab_outline", cx, |s| {
                                s.spec.sidebar_tab_outline = v
                            });
                        },
                    ))
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(px(11.))
                            .text_color(muted(&style))
                            .child("LaceStyle knobs (saved in the style section)"),
                    )
                    .child(spin_row(
                        &w,
                        "ed-font-scale",
                        "Font scale",
                        Setting::StyleFontScale,
                        f64::from(self.style.font_scale),
                        0.75,
                        2.0,
                        0.05,
                        2,
                        |s, v, cx| {
                            s.edit("style.font_scale", cx, |s| s.style.font_scale = v as f32);
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-control-h",
                        "Control height",
                        Setting::StyleControlHeight,
                        f64::from(self.style.control_height),
                        16.,
                        48.,
                        1.,
                        0,
                        |s, v, cx| {
                            s.edit("style.control_height", cx, |s| {
                                s.style.control_height = v as f32
                            });
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-splitter-l",
                        "Splitter grip",
                        Setting::StyleSplitterLength,
                        f64::from(self.style.splitter_length),
                        10.,
                        150.,
                        5.,
                        0,
                        |s, v, cx| {
                            s.edit("style.splitter_length", cx, |s| {
                                s.style.splitter_length = v as f32
                            });
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-scroll-w",
                        "Scrollbar width",
                        Setting::StyleScrollbarWidth,
                        f64::from(self.style.scrollbar_width),
                        6.,
                        24.,
                        1.,
                        0,
                        |s, v, cx| {
                            s.edit("style.scrollbar_width", cx, |s| {
                                s.style.scrollbar_width = v as f32
                            });
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-scroll-rest",
                        "Scrollbar rest",
                        Setting::StyleScrollbarRest,
                        f64::from(self.style.scrollbar_rest),
                        1.,
                        10.,
                        1.,
                        0,
                        |s, v, cx| {
                            s.edit("style.scrollbar_rest", cx, |s| {
                                s.style.scrollbar_rest = v as f32
                            });
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-scroll-grow",
                        "Scrollbar grow ms",
                        Setting::StyleScrollbarGrowMs,
                        f64::from(self.style.scrollbar_grow_ms),
                        0.,
                        1000.,
                        25.,
                        0,
                        |s, v, cx| {
                            s.edit("style.scrollbar_grow_ms", cx, |s| {
                                s.style.scrollbar_grow_ms = v as f32
                            });
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-shadow-strength",
                        "Shadow strength",
                        Setting::StyleShadowStrength,
                        f64::from(self.style.shadow_strength),
                        0.,
                        3.,
                        0.05,
                        2,
                        |s, v, cx| {
                            s.edit("style.shadow_strength", cx, |s| {
                                s.style.shadow_strength = v as f32
                            });
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-shadow-blur",
                        "Shadow blur",
                        Setting::StyleShadowBlur,
                        f64::from(self.style.shadow_blur),
                        0.,
                        3.,
                        0.05,
                        2,
                        |s, v, cx| {
                            s.edit("style.shadow_blur", cx, |s| s.style.shadow_blur = v as f32);
                        },
                    ))
                    .child(spin_row(
                        &w,
                        "ed-popup-shadow",
                        "Popup shadow",
                        Setting::StylePopupShadow,
                        f64::from(self.style.popup_shadow),
                        0.,
                        3.,
                        0.05,
                        2,
                        |s, v, cx| {
                            s.edit("style.popup_shadow", cx, |s| s.style.popup_shadow = v as f32);
                        },
                    ))
                    .child(switch_row(
                        &w,
                        "ed-field-outline",
                        "Field outline",
                        Setting::StyleFieldOutline,
                        self.style.field_outline,
                        |s, v, cx| {
                            s.edit("style.field_outline", cx, |s| s.style.field_outline = v);
                        },
                    ))
                    .child(switch_row(
                        &w,
                        "ed-scroll-overlay",
                        "Overlay scrollbars",
                        Setting::StyleScrollbarOverlay,
                        self.style.scrollbar_overlay,
                        |s, v, cx| {
                            s.edit("style.scrollbar_overlay", cx, |s| {
                                s.style.scrollbar_overlay = v
                            });
                        },
                    ))
                    .child(
                        row()
                            .child(setting_tip(
                                "tip-ed-reset-style",
                                Setting::StyleReset,
                                lw::PushButton::new("ed-reset-style", "Reset style / geometry")
                                    .on_click(tap(&w, |s, _, cx| s.reset_style(cx))),
                            ))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(muted(&style))
                                    .child(format!(
                                        "button auto {button_radius_auto} · frame auto {frame_radius_auto}"
                                    )),
                            ),
                    ),
            );

        // Overrides section.
        let mut overrides_col = div().flex().flex_col().gap(px(4.));
        for &(role, gloss) in doc::OVERRIDABLE_ROLES {
            let value = self.overrides.get(role).copied();
            let fallback = doc::role_colour(role, &tokens);
            let check = lw::CheckBox::new(format!("ov-on-{role}"))
                .checked(value.is_some())
                .on_change(on(&w, move |s: &mut Studio, v: CheckState, _, cx| {
                    let on = v == CheckState::Checked;
                    s.edit(&format!("ov.set.{role}"), cx, |s| {
                        if on {
                            s.overrides.entry(role.to_owned()).or_insert(fallback);
                        } else {
                            s.overrides.remove(role);
                        }
                    });
                }));
            let mut r = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(check)
                .child(
                    div()
                        .w(px(152.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(11.)).child(role))
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(muted(&style))
                                .whitespace_nowrap()
                                .child(gloss),
                        ),
                );
            if let Some(c) = value {
                r = r.child(colour_button(
                    &style,
                    &w,
                    format!("ov-{role}"),
                    ColorTarget::Override(role.to_owned()),
                    c,
                ));
                if let Some(tag) = low_contrast_tag(override_contrast(role, c, &tokens), ratio) {
                    r = r.child(tag);
                }
                if let Some(applied) = self.report.applied.iter().find(|a| a.role == role)
                    && applied.corrected()
                {
                    r = r.child(
                        div()
                            .text_size(px(10.))
                            .text_color(muted(&style))
                            .child(format!("→ {}", color::hex_str(applied.published))),
                    );
                }
            } else {
                r = r.child(
                    div()
                        .text_size(px(11.))
                        .text_color(muted(&style))
                        .child("—"),
                );
            }
            let role_tip =
                help::role_text(role).expect("every overridable role has a tooltip");
            overrides_col =
                overrides_col.child(with_tip(format!("tip-ov-{role}"), role_tip, r));
        }
        if let Some(error) = &self.override_error {
            overrides_col = overrides_col.child(lw::Alert::new(Tone::Danger, error.clone()));
        }
        overrides_col = overrides_col.child(
            div()
                .mt(px(6.))
                .text_size(px(11.))
                .text_color(muted(&style))
                .child("Not overridable — Lace derives these from other roles:"),
        );
        for &(role, why) in lace_gpui::overrides::UNSUPPORTED {
            let tip = help::unsupported_text(role)
                .expect("every unsupported role has a tooltip");
            let row = div()
                .flex()
                .gap(px(4.))
                .text_size(px(10.))
                .child(div().flex_none().child(format!("{role}:")))
                .child(div().text_color(muted(&style)).child(why));
            overrides_col =
                overrides_col.child(with_tip(format!("tip-unsup-{role}"), tip, row));
        }
        let overrides_section = lw::CollapsibleGroupBox::new("sec-overrides", "Role overrides")
            .default_open(false)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(muted(&style))
                            .child(
                                "Pin a role's colour on top of the base theme; Lace checks each \
                                 against its contrast rule.",
                            ),
                    )
                    .child(overrides_col)
                    .child(setting_tip(
                        "tip-ed-reset-overrides",
                        Setting::OverridesReset,
                        lw::PushButton::new("ed-reset-overrides", "Reset overrides")
                            .on_click(tap(&w, |s, _, cx| s.reset_overrides(cx))),
                    )),
            );

        // App profile section.
        let widget_style_ix = match self.app.widget_style {
            WidgetStyleDoc::Theme => 0,
            WidgetStyleDoc::LaceBase => 1,
        };
        let focus_mode = SidebarFocus::from(self.app.sidebar_focus);
        let focus_ix = SidebarFocus::ALL
            .iter()
            .position(|m| *m == focus_mode)
            .unwrap_or(0);
        let preset_ix = self.app.dock_preset.index();
        let radius_lg = f32::from(cx.theme().radius_lg);
        let (def_gap, def_outer, def_radius) = match self.app.dock_preset {
            DockPreset::Flagship => (7.0, 6.0, radius_lg),
            DockPreset::Minimal => (4.0, 0.0, 0.0),
            DockPreset::Stock => (0.0, 0.0, 0.0),
        };
        let app_section = lw::CollapsibleGroupBox::new("sec-app", "App profile")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(switch_row(
                        &w,
                        "ed-modern",
                        "Modern look",
                        Setting::AppModernLook,
                        self.app.modern_look,
                        |s, v, cx| {
                            s.edit("app.modern_look", cx, |s| s.app.modern_look = v);
                        },
                    ))
                    .child(switch_row(
                        &w,
                        "ed-pill-tabs",
                        "Pill tabs",
                        Setting::AppPillTabs,
                        self.app.pill_tabs,
                        |s, v, cx| {
                            s.edit("app.pill_tabs", cx, |s| s.app.pill_tabs = v);
                        },
                    ))
                    .child(optional_number_row(
                        &style,
                        &w,
                        "ed-pill-radius",
                        "Pill radius",
                        Setting::AppPillRadius,
                        self.app.pill_radius,
                        spec.tab_radius as f32,
                        "follows theme default",
                        0.,
                        24.,
                        1.,
                        0,
                        |s, v, cx| {
                            s.edit("app.pill_radius", cx, |s| s.app.pill_radius = v);
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-widget-style",
                        "gpui-kit widgets",
                        Setting::AppWidgetStyle,
                        &["Theme only", "Lace style (LaceBase)"],
                        Some(widget_style_ix),
                        |s, i, cx| {
                            let v = if i == 0 {
                                WidgetStyleDoc::Theme
                            } else {
                                WidgetStyleDoc::LaceBase
                            };
                            s.edit("app.widget_style", cx, |s| s.app.widget_style = v);
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-dock-preset",
                        "Dock preset",
                        Setting::AppDockPreset,
                        &DockPreset::ALL.iter().map(|p| p.label()).collect::<Vec<_>>(),
                        Some(preset_ix),
                        |s, i, cx| {
                            let v = DockPreset::ALL[i.min(2)];
                            s.edit("app.dock_preset", cx, |s| s.app.dock_preset = v);
                        },
                    ))
                    .child(optional_number_row(
                        &style,
                        &w,
                        "ed-dock-gap",
                        "Dock gap",
                        Setting::AppDockGap,
                        self.app.dock.gap,
                        def_gap,
                        "follows preset",
                        0.,
                        24.,
                        1.,
                        0,
                        |s, v, cx| s.edit("app.dock.gap", cx, |s| s.app.dock.gap = v),
                    ))
                    .child(optional_number_row(
                        &style,
                        &w,
                        "ed-dock-outer",
                        "Dock outer inset",
                        Setting::AppDockGapOuter,
                        self.app.dock.gap_outer,
                        def_outer,
                        "follows preset",
                        0.,
                        24.,
                        1.,
                        0,
                        |s, v, cx| s.edit("app.dock.gap_outer", cx, |s| s.app.dock.gap_outer = v),
                    ))
                    .child(optional_number_row(
                        &style,
                        &w,
                        "ed-dock-radius",
                        "Panel radius",
                        Setting::AppDockPanelRadius,
                        self.app.dock.panel_radius,
                        def_radius,
                        "follows preset",
                        0.,
                        24.,
                        1.,
                        0,
                        |s, v, cx| {
                            s.edit("app.dock.panel_radius", cx, |s| {
                                s.app.dock.panel_radius = v
                            })
                        },
                    ))
                    .child(combo_row(
                        &w,
                        "ed-sidebar-focus",
                        "Sidebar focus",
                        Setting::AppSidebarFocus,
                        &SidebarFocus::ALL.iter().map(|m| m.label()).collect::<Vec<_>>(),
                        Some(focus_ix),
                        |s, i, cx| {
                            let v = SidebarFocusDoc::from(SidebarFocus::ALL[i.min(2)]);
                            s.edit("app.sidebar_focus", cx, |s| s.app.sidebar_focus = v);
                        },
                    ))
                    .child(
                        row()
                            .child(setting_tip(
                                "tip-ed-reset-app",
                                Setting::AppResetProfile,
                                lw::PushButton::new("ed-reset-app", "Reset app profile")
                                    .on_click(tap(&w, |s, _, cx| s.reset_app(cx))),
                            ))
                            .child(setting_tip(
                                "tip-ed-reset-all-2",
                                Setting::BaseResetAll,
                                lw::PushButton::new("ed-reset-all-2", "Reset all")
                                    .on_click(tap(&w, |s, _, cx| s.reset_all(cx))),
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(muted(&style))
                            .child(
                                "App profile settings live in the studio file's app section, \
                                 not in the palette-only theme JSON.",
                            ),
                    ),
            );

        lw::ScrollArea::with("studio-editor", pane(&style))
            .scrollbars(lw::ScrollbarVisibility::Always)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(base_section)
                    .child(palette_section)
                    .child(derivation_section)
                    .child(style_section)
                    .child(overrides_section)
                    .child(app_section),
            )
            .into_any_element()
    }

    // -- root rendering -----------------------------------------------------

    fn menu_button(&self, kind: MenuKind, label: &'static str, w: &WeakEntity<Studio>) -> Div {
        let open = self.menu_open == Some(kind);
        let entries = Rc::new(self.entries_for(kind));
        let nav = self.menu_nav.clone();
        let w_toggle = w.clone();
        let button = div().relative().child(
            lw::MenuBarItem::new(kind.id(), label)
                .open(open)
                .on_click(tap(&w_toggle, move |s: &mut Studio, _, cx| {
                    s.toggle_menu(kind, cx)
                })),
        );
        if !open {
            return button;
        }
        let entries_hover = entries.clone();
        let entries_click = entries.clone();
        let w_hover = w.clone();
        let w_click = w.clone();
        button.child(
            deferred(
                div()
                    .absolute()
                    .top(px(28.))
                    .left_0()
                    .child(
                        lw::Menu::new(kind.menu_id(), entries, nav)
                            .on_hover(move |path: &[usize], window, cx| {
                                let entries = entries_hover.clone();
                                let _ = w_hover.update(cx, |s: &mut Studio, cx| {
                                    let wait = s.menu_hover.enter(&mut s.menu_nav, path);
                                    wait_menu(wait, entries, |s| (&mut s.menu_hover, &mut s.menu_nav), window, cx);
                                    cx.notify();
                                });
                            })
                            .on_activate(move |path: &[usize], _window, cx| {
                                let path = path.to_vec();
                                let entries = entries_click.clone();
                                let _ = w_click.update(cx, |s: &mut Studio, cx| {
                                    s.menu_activate(kind, &entries, &path, cx);
                                });
                            }),
                    ),
            )
            .with_priority(100),
        )
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> Div {
        let style = cx.lace().clone();
        let w = cx.entity().downgrade();
        let line = hsla(rules::frame_line(&style, State::NORMAL));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(40.))
            .px(px(8.))
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .w(px(148.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(lucide("palette"))
                    .child("Lace Theme Studio"),
            )
            .child(self.menu_button(MenuKind::File, "File", &w))
            .child(self.menu_button(MenuKind::Edit, "Edit", &w))
            .child(self.menu_button(MenuKind::View, "View", &w))
            .child(div().w(px(10.)))
            .child(
                lw::ToolButton::new("tb-undo", "Undo")
                    .disabled(self.undo.is_empty())
                    .on_click(tap(&w, |s, _, cx| s.undo(cx))),
            )
            .child(
                lw::ToolButton::new("tb-redo", "Redo")
                    .disabled(self.redo.is_empty())
                    .on_click(tap(&w, |s, _, cx| s.redo(cx))),
            )
            .child(
                lw::ToolButton::new("tb-open", "Open")
                    .auto_raise()
                    .on_click(tap(&w, |s, _, cx| s.open_dialog(cx))),
            )
            .child(
                lw::ToolButton::new("tb-save", "Save")
                    .auto_raise()
                    .on_click(tap(&w, |s, _, cx| s.save(cx))),
            )
            .child(
                lw::ToolButton::new("tb-export", "Export theme")
                    .auto_raise()
                    .on_click(tap(&w, |s, _, cx| s.export_palette_dialog(cx))),
            )
            .child(div().flex_1().min_w_0())
            .child(
                div()
                    .max_w(px(560.))
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(style.small_font_size))
                    .text_color(muted(&style))
                    .child(self.status.clone()),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn oklch_slider(
        &self,
        style: &LaceStyle,
        w: &WeakEntity<Studio>,
        id: &'static str,
        label: &'static str,
        value: f64,
        min: f64,
        max: f64,
        part: OklchPart,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .w(px(64.))
                    .flex_none()
                    .text_size(px(11.))
                    .child(label),
            )
            .child(
                div().flex_1().min_w_0().child(
                    lw::Slider::new(id, value)
                        .range(min, max)
                        .on_change(on(w, move |s: &mut Studio, v: f64, window, cx| {
                            s.set_oklch_part(part, v, window, cx)
                        })),
                ),
            )
            .child(
                div()
                    .w(px(38.))
                    .flex_none()
                    .text_size(px(10.))
                    .text_color(muted(style))
                    .child(format!("{value:.2}")),
            )
    }

    fn colour_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let target = self.editing.clone()?;
        let style = cx.lace().clone();
        let pal = *style.pal(State::NORMAL);
        let w = cx.entity().downgrade();
        let colour = self.current_colour(&target);
        let hex_text = self.hex_input.read(cx).value().to_string();
        let hex_valid = doc::parse_hex(&hex_text).is_some();
        let floor = contrast_target(Role::Text, self.spec.contrast);
        let mut content = lw::popup_panel(&style)
            .w(px(310.))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                row()
                    .child(div().flex_1().child(target.title()))
                    .child(
                        lw::ToolButton::new("pop-done", "Done").on_click(tap(
                            &w,
                            |s, window, cx| s.close_colour(window, cx),
                        )),
                    ),
            );
        if let Some(c) = colour {
            let ratio = match &target {
                ColorTarget::Spec(key) => spec_contrast(&self.spec, &self.tokens, key, c),
                ColorTarget::Override(role) => override_contrast(role, c, &self.tokens),
            };
            let (l, ch, h) = color::to_oklch(c);
            let a = f64::from(c[3]);
            content = content
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .size(px(34.))
                                .flex_none()
                                .rounded(px(4.))
                                .bg(hsla(c))
                                .border_1()
                                .border_color(hsla(rules::frame_line(&style, State::NORMAL))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .child(lw::LineEdit::new("pop-hex", &self.hex_input)),
                        )
                        .children(low_contrast_tag(ratio, floor)),
                )
                .child(if hex_valid {
                    div()
                        .text_size(px(10.))
                        .text_color(muted(&style))
                        .child(format!(
                            "text contrast {ratio:.2}:1 · theme floor {floor:.1}:1"
                        ))
                        .into_any_element()
                } else {
                    div()
                        .text_size(px(10.))
                        .text_color(hsla(pal.placeholder))
                        .child("hex: #rgb, #rrggbb or #rrggbbaa")
                        .into_any_element()
                })
                .child(self.oklch_slider(
                    &style,
                    &w,
                    "pop-l",
                    "Lightness",
                    l,
                    0.,
                    1.,
                    OklchPart::Lightness,
                ))
                .child(self.oklch_slider(
                    &style,
                    &w,
                    "pop-c",
                    "Chroma",
                    ch,
                    0.,
                    0.37,
                    OklchPart::Chroma,
                ))
                .child(self.oklch_slider(
                    &style,
                    &w,
                    "pop-h",
                    "Hue",
                    h,
                    0.,
                    360.,
                    OklchPart::Hue,
                ))
                .child(self.oklch_slider(
                    &style,
                    &w,
                    "pop-a",
                    "Alpha",
                    a,
                    0.,
                    255.,
                    OklchPart::Alpha,
                ));
        } else {
            content = content.child("This colour is unset.");
        }
        Some(
            div()
                .absolute()
                .top(px(POPUP_TOP))
                .left(px(POPUP_LEFT))
                .occlude()
                .child(content)
                .into_any_element(),
        )
    }
}

impl Render for Studio {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let pal = *style.pal(State::NORMAL);
        let line = hsla(rules::frame_line(&style, State::NORMAL));
        let w = cx.entity().downgrade();
        let editor = self.editor(cx);
        let top = self.top_bar(cx);
        let popup = self.colour_popup(cx);

        let mut root = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .key_context("lace-theme-studio")
            .bg(hsla(pal.window))
            .text_color(hsla(pal.window_text))
            .text_size(px(style.font_size))
            .font_family("Segoe UI")
            .on_action(cx.listener(|this, _: &UndoAction, _window, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &RedoAction, _window, cx| this.redo(cx)))
            .on_action(cx.listener(|this, _: &SaveAction, _window, cx| this.save(cx)))
            .child(top)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(452.))
                            .flex_none()
                            .h_full()
                            .border_r_1()
                            .border_color(line)
                            .child(editor),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .child(self.sidebars.clone()),
                    ),
            );
        if let Some(popup) = popup {
            let w_close = w.clone();
            root = root
                .child(div().absolute().inset_0().on_mouse_down(
                    MouseButton::Left,
                    move |_: &MouseDownEvent, window, cx| {
                        let _ = w_close.update(cx, |s: &mut Studio, cx| {
                            s.close_colour(window, cx);
                        });
                    },
                ))
                .child(popup);
        }
        root
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            skin::apply("midnight", cx);
            lace_widgets::install_preset("midnight", cx);
            cx.bind_keys([
                KeyBinding::new("ctrl-z", UndoAction, None),
                KeyBinding::new("ctrl-y", RedoAction, None),
                KeyBinding::new("ctrl-shift-z", RedoAction, None),
                KeyBinding::new("ctrl-s", SaveAction, None),
            ]);

            let bounds = Bounds::centered(None, size(px(1440.0), px(920.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Lace Theme Studio".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Studio::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}

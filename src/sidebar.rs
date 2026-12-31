//! Lace's auto-hide sidebars: a rail of tabs along the window's left, right
//! and bottom edges, each standing for a panel pinned out of the dock. A tab
//! slides its panel out over the dock: hovering it peeks (and the panel hides
//! again once the pointer leaves), clicking it opens and focuses the panel
//! (it stays until a click elsewhere, Escape, or another click on the tab).
//!
//! gpui-kit's dock has no sidebars, so this is built beside it from public
//! API: [`Sidebars`] wraps the [`DockArea`] in its own view, pinning removes
//! the panel from the dock while keeping its view alive, and unpinning adds
//! it back to the group it came from. The title bar's pin button reaches it
//! through [`PinTarget`], which [`Sidebars::new`] installs on the
//! [`GeometryDockSkin`].
//!
//! `DockArea::remove_panel` is generic over the panel type, so a panel can
//! only be pinned once the host has named it with [`Sidebars::pinnable`].
//!
//! Lace's sidebar tab paints its label turned a quarter; gpui lays text out
//! horizontally only, so the label is drawn as SVG text (gpui's SVG renderer
//! shapes text with the system fonts) and tinted like an icon.

use std::{cell::Cell, collections::HashMap, rc::Rc, sync::Arc, time::{Duration, Instant}};

use gpui_kit::base::dock::{
    AnyDrag, DockArea, DockEvent, DockLayout, DockPlacement, DragPanel, DropTarget, InsertTarget,
    NodeId, PaneRef, Panel as BasePanel,
    PanelId, PanelView,
};
use gpui_kit::component::dock::PanelHandle;
use gpui_kit::base::Placement;
use gpui_kit::component::Icon;
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::gpui::{
    canvas, div, font, prelude::FluentBuilder as _, px, rems, svg, AnyElement, App, AppContext as _,
    Bounds, Context, Entity, FocusHandle, FontWeight, Global, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, linear_color_stop, linear_gradient, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    Render, SharedString, Size, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    TextRun, WeakEntity, Window,
};

use crate::edge_bands::{self, BandEdge, DockBandsState, EdgeBand, BAND_HEIGHT};
use crate::floating::FloatingPane;
use crate::restore::DockSpot;

use crate::dock_icons::{tab_icon, tab_label, DockIcon};
use crate::edge_tabs::{chrome_button, PinTarget, TITLE_BUTTON, TITLE_BUTTON_GAP};
use crate::typography::{scaled, TEXT_SIZE};
use crate::engine::SideTabFlat;
use crate::geometry::GeometryDockSkin;

/// Pointer rest on a tab before its panel peeks out (Lace's hover delay).
const SHOW_DELAY: Duration = Duration::from_millis(150);
/// Grace after the pointer leaves before a peeked panel hides.
const HIDE_DELAY: Duration = Duration::from_millis(400);
const SLIDE_DURATION: Duration = Duration::from_millis(145);
/// The smallest panel Lace lets a sidebar overlay shrink to.
const MIN_WIDTH: Pixels = px(200.);
const MIN_HEIGHT: Pixels = px(150.);
/// What a resize always leaves of the dock behind the overlay.
const MIN_CENTER_GAP: Pixels = px(50.);
/// The resize grip on the overlay's inner edge.
const GRIP: Pixels = px(8.);
/// Space between a rail and its overlay, and around a maximized one.
const INSET: Pixels = px(2.);
/// The space a centred tab leaves between itself and its rail's edge.
const RAIL_SLACK: Pixels = px(1.);
/// Gap between pill rail tabs.
const PILL_GAP: Pixels = px(4.);
/// Opacity share of the raised shadow a hovered pill rail tab casts.
const PILL_HOVER_SHADOW: f32 = 0.45;

/// The dock's live spacing, for placing the slide-out panel like a pane.
#[derive(Clone, Copy)]
struct DockSpacing {
    dock: crate::geometry::DockGeometryStyle,
    /// Inset along the rail (top/bottom for side rails): the dock's outer inset.
    lead: Pixels,
    /// Inset from the rail: the same padding the dock frame keeps there.
    side: Pixels,
}
/// Which window edge a sidebar runs along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SideEdge {
    Left,
    Right,
    Bottom,
}

impl SideEdge {
    fn vertical(self) -> bool {
        self != SideEdge::Bottom
    }

    /// The dock region a rail on this edge is nearest, for a panel pinned
    /// from the centre.
    fn placement(self) -> DockPlacement {
        match self {
            SideEdge::Left => DockPlacement::Left,
            SideEdge::Right => DockPlacement::Right,
            SideEdge::Bottom => DockPlacement::Bottom,
        }
    }
}

// ---------------------------------------------------------------------------
// Persistence
// ---------------------------------------------------------------------------

/// Where a pinned panel came from, so unpinning can put it back.
///
/// A [`NodeId`] is minted per run, so `node` only helps within one; across a
/// restart the group is found again by `path` and `tab` (see
/// [`crate::restore::DockSpot`]), falling back to the nearest group when the
/// layout has changed.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SidebarOrigin {
    pub placement: DockPlacement,
    /// The full-width band the panel will return to when unpinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<BandEdge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<u64>,
    /// Child indices from the region's root down to the group.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<usize>,
    /// The panel's index among the group's tabs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<usize>,
}

impl SidebarOrigin {
    fn spot(&self) -> DockSpot {
        DockSpot {
            placement: self.placement,
            band: self.band,
            path: self.path.clone(),
            tab: self.tab,
        }
    }
}

/// One pinned panel, as a saved layout names it.
///
/// The panel is named by the host's [`Sidebars::key`], never by `PanelId`:
/// an entity id is only stable for as long as that entity lives, and a saved
/// layout outlives the process.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SidebarEntry {
    pub key: String,
    pub edge: SideEdge,
    /// The slide-out panel's width (side rails) or height (the bottom rail).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extent: Option<Pixels>,
    pub origin: SidebarOrigin,
    /// Whether its panel was open when the layout was saved.
    #[serde(default)]
    pub open: bool,
}

impl SidebarEntry {
    /// A minimal entry, for a test or a hand-written layout file.
    pub fn new(key: impl Into<String>, edge: SideEdge) -> Self {
        Self {
            key: key.into(),
            edge,
            extent: None,
            origin: SidebarOrigin {
                placement: edge.placement(),
                band: None,
                node: None,
                path: Vec::new(),
                tab: None,
            },
            open: false,
        }
    }
}

/// The pinned panels, in rail order — everything [`DockAreaState`] cannot
/// describe, because a pinned panel is out of the dock.
///
/// [`DockAreaState`]: gpui_kit::base::dock::DockAreaState
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SidebarsState {
    /// Matches the dock state's version, so a host can version them together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<usize>,
    pub entries: Vec<SidebarEntry>,
}

impl SidebarsState {
    /// A state holding `entries`, in rail order.
    pub fn new(entries: Vec<SidebarEntry>) -> Self {
        Self {
            version: None,
            entries,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The entry a key names.
    pub fn get(&self, key: &str) -> Option<&SidebarEntry> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    /// Split the saved entries into the ones the host can provide now and the
    /// ones it cannot, keeping rail order in both.
    ///
    /// `available` answers for a key: true when the host has that panel.
    /// Separating the two is what lets a missing panel keep its place (see
    /// [`crate::placeholder`]) instead of dropping out of the layout.
    pub fn partition(
        &self,
        available: impl Fn(&str) -> bool,
    ) -> (Vec<SidebarEntry>, Vec<SidebarEntry>) {
        let mut provided = Vec::new();
        let mut missing = Vec::new();
        for entry in &self.entries {
            if available(&entry.key) {
                provided.push(entry.clone());
            } else {
                missing.push(entry.clone());
            }
        }
        (provided, missing)
    }
}

/// One pinned panel as [`Sidebars::save`] sees it, before its host key is
/// attached. Public so a host or a test can build the state without an
/// `App`; [`Sidebars`] fills it in itself.
#[derive(Clone, Debug, PartialEq)]
pub struct PinnedEntry {
    pub id: PanelId,
    pub edge: SideEdge,
    pub extent: Option<Pixels>,
    pub placement: DockPlacement,
    pub band: Option<BandEdge>,
    pub node: Option<u64>,
    pub path: Vec<usize>,
    pub tab: Option<usize>,
}

/// Assemble a [`SidebarsState`] from what the sidebars hold.
///
/// Pure, and separate from [`Sidebars::save`] for that reason: the assembly
/// is where entries get lost, so it is the part worth testing without a
/// window. A pinned panel with no host key cannot be named in a file, so it
/// is left out — [`Sidebars::key`] is what puts it in.
pub fn sidebars_state(
    pinned: &[PinnedEntry],
    keys: &HashMap<PanelId, SharedString>,
    open: Option<PanelId>,
    missing: &[SidebarEntry],
) -> SidebarsState {
    let mut entries: Vec<SidebarEntry> = pinned
        .iter()
        .filter_map(|entry| {
            let key = keys.get(&entry.id)?;
            Some(SidebarEntry {
                key: key.to_string(),
                edge: entry.edge,
                extent: entry.extent,
                origin: SidebarOrigin {
                    placement: entry.placement,
                    band: entry.band,
                    node: entry.node,
                    path: entry.path.clone(),
                    tab: entry.tab,
                },
                open: open == Some(entry.id),
            })
        })
        .collect();
    // A panel from an uninstalled extension keeps the place it had.
    entries.extend(missing.iter().cloned());
    SidebarsState {
        version: None,
        entries,
    }
}

/// Answers for a saved key: the view behind it, or `None` when this build has
/// no such panel. A restore hands it the window and the app, because building
/// a panel is a gpui operation.
pub type PanelResolver<'a> =
    dyn FnMut(&str, &mut Window, &mut App) -> Option<Arc<dyn PanelView>> + 'a;

/// What a restore could not do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RestoreReport {
    /// Entries that were pinned again.
    pub restored: Vec<String>,
    /// Entries whose panel the host could not provide. They are kept, and
    /// saved back out, so the layout survives a missing extension.
    pub missing: Vec<String>,
    /// Entries the sidebars already held, left as they were.
    pub skipped: Vec<String>,
}

impl RestoreReport {
    /// Whether every saved entry came back.
    pub fn is_complete(&self) -> bool {
        self.missing.is_empty()
    }
}

/// The sidebar geometry and colours of the installed theme. [`crate::skin`]
/// installs it with every theme; the default is a neutral dark rail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarStyle {
    /// Rail thickness. Lace's `SIDEBAR.width`.
    pub rail: Pixels,
    pub rail_bg: Hsla,
    pub tab_bg_active: Hsla,
    /// A hovered tab fills with a left-to-right gradient from `tab_bg_hover`
    /// to this, as Lace's `tab_bg_hover_start`/`_end`.
    pub tab_bg_hover: Hsla,
    pub tab_bg_hover_end: Hsla,
    pub tab_text: Hsla,
    pub tab_text_active: Hsla,
    /// Outline width; zero for the classic flat rail.
    pub outline: Pixels,
    pub outline_normal: Hsla,
    pub outline_active: Hsla,
    pub outline_hover: Hsla,
    pub flat: SideTabFlat,
    pub tab_radius: Pixels,
    pub indicator: Hsla,
    pub indicator_width: Pixels,
    pub panel_bg: Hsla,
    pub panel_border: Hsla,
    pub panel_focus: Hsla,
    pub panel_border_width: Pixels,
    pub panel_radius: Pixels,
    pub title_text: Hsla,
    /// The title bar's height. Lace's `SIDEPANEL.height`.
    pub title_height: Pixels,
    /// Draw each rail tab as a separate rounded pill at the regular tab size.
    pub pill: bool,
    /// Pill corner radius override. `None` follows [`Self::tab_radius`]; a
    /// value at least half the pill's cross-axis size gives fully round ends.
    pub pill_radius: Option<Pixels>,
}

impl Default for SidebarStyle {
    fn default() -> Self {
        let gray = |l: f32| gpui_kit::gpui::hsla(0., 0., l, 1.);
        Self {
            rail: px(30.),
            rail_bg: gray(0.1),
            tab_bg_active: gray(0.18),
            tab_bg_hover: gray(0.22),
            tab_bg_hover_end: gray(0.22),
            tab_text: gray(0.75),
            tab_text_active: gray(1.),
            outline: px(0.),
            outline_normal: gpui_kit::gpui::transparent_black(),
            outline_active: gpui_kit::gpui::transparent_black(),
            outline_hover: gpui_kit::gpui::transparent_black(),
            flat: SideTabFlat::All,
            tab_radius: px(4.),
            indicator: gpui_kit::gpui::hsla(0.58, 0.8, 0.55, 1.),
            indicator_width: px(3.),
            panel_bg: gray(0.16),
            panel_border: gray(0.28),
            panel_focus: gpui_kit::gpui::hsla(0.58, 0.8, 0.55, 1.),
            panel_border_width: px(1.),
            panel_radius: px(4.),
            title_text: gray(0.95),
            title_height: px(30.),
            pill: false,
            pill_radius: None,
        }
    }
}

impl Global for SidebarStyle {}

/// A pill rail tab's outline, sourced from the rail and dock tab tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PillOutline {
    width: Pixels,
    normal: Hsla,
    hover: Hsla,
    active: Hsla,
}

impl SidebarStyle {
    /// The style the running app installed, or the default.
    /// Its rails and title bar are as large as the app's font size asks.
    pub fn current(cx: &App) -> Self {
        let style = cx.try_global::<Self>().copied().unwrap_or_default();
        Self {
            rail: scaled(style.rail, cx),
            title_height: scaled(style.title_height, cx),
            ..style
        }
    }

    /// The outline of a pill rail tab: the rail's tab-line width and colours,
    /// falling back to the dock tab line tokens where the rail leaves its
    /// resting outline transparent. The width uses the indicator thickness
    /// for classic rails without an outline.
    fn pill_outline(&self, edges: &crate::edge_tabs::TabEdgeStyle) -> PillOutline {
        let width = if self.outline > px(0.) {
            self.outline
        } else {
            self.indicator_width.max(px(0.))
        };
        let normal = if self.outline_normal.a > 0. {
            self.outline_normal
        } else if edges.outline_color.a > 0. {
            edges.outline_color
        } else {
            gpui_kit::gpui::transparent_black()
        };
        let hover = if self.outline_hover.a > 0. {
            self.outline_hover
        } else if edges.outline_color.a > 0. {
            edges.outline_color
        } else {
            normal
        };
        let active = if self.outline_active.a > 0. {
            self.outline_active
        } else if edges.outline_active.a > 0. {
            edges.outline_active
        } else {
            self.indicator
        };
        PillOutline { width, normal, hover, active }
    }

    /// Install `style` for every sidebar in the app.
    pub fn install(style: Self, cx: &mut App) {
        cx.set_global(style);
    }

    /// The outline a tab paints in one state, or `None` when that state has
    /// none (a transparent colour means none, as in Lace).
    fn outline_for(&self, active: bool, hovered: bool) -> Option<Hsla> {
        if self.outline <= px(0.) {
            return None;
        }
        let color = if active {
            self.outline_active
        } else if hovered {
            self.outline_hover
        } else {
            self.outline_normal
        };
        (color.a > 0.).then_some(color)
    }
}

/// How a host-named panel leaves the dock: `DockArea::remove_panel` needs
/// the concrete entity, so it is captured when the panel is named.
type Remover = Rc<dyn Fn(&mut DockArea, &mut Window, &mut Context<DockArea>)>;

struct Pinnable {
    remove: Remover,
    icon: Option<Icon>,
}

struct Pinned {
    id: PanelId,
    view: Arc<dyn PanelView>,
    edge: SideEdge,
    /// Where it came from, to go back to on unpin.
    placement: DockPlacement,
    /// The group it left. `None` for an entry a restore brought back: a node
    /// id is minted per run, so a saved one names nothing here.
    node: Option<gpui_kit::base::dock::NodeId>,
    /// Where that group sat, which survives a restart; `spot.placement` is
    /// always `placement`.
    spot: DockSpot,
}

/// A sidebar tab in flight. The dock hands it back in
/// [`DockEvent::DragDrop`] when it lands on a group.
struct SidebarDrag {
    panel: PanelId,
}

struct Slide {
    panel: PanelId,
    from: f32,
    to: f32,
    started: Instant,
}

impl Slide {
    fn progress(&self, now: Instant) -> f32 {
        let time = (now.duration_since(self.started).as_secs_f32() / SLIDE_DURATION.as_secs_f32()).min(1.0);
        let eased = 1.0 - (1.0 - time).powi(3);
        self.from + (self.to - self.from) * eased
    }
}

/// gpui-base handles ordinary tab drags within one area. Its host drop
/// event lets the wrapper resolve a tab from any of its three areas.
pub(crate) struct AreaDrag {
    pub panel: PanelId,
    pub source: NodeId,
    tab: Cell<Option<TabDrop>>,
}

#[derive(Clone, Copy)]
struct TabDrop {
    ix: Option<usize>,
    activate: bool,
}

impl AreaDrag {
    pub fn to_tab(&self, ix: Option<usize>, activate: bool) {
        self.tab.set(Some(TabDrop { ix, activate }));
    }

    pub fn new(drag: &DragPanel) -> Self {
        Self {
            panel: drag.panel(),
            source: drag.source(),
            tab: Cell::new(None),
        }
    }
}

/// The main dock surrounded by full-width edge bands and auto-hide rails.
/// Render this in place of the [`DockArea`].
pub struct Sidebars {
    area: Entity<DockArea>,
    bands: [Option<EdgeBand>; 2],
    skin: GeometryDockSkin,
    _dock_style_changed: Subscription,
    pinnable: HashMap<PanelId, Pinnable>,
    pinned: Vec<Pinned>,
    open: Option<PanelId>,
    slide: Option<Slide>,
    /// Opened by hovering: hides again once the pointer leaves.
    peek: bool,
    maximized: bool,
    extents: HashMap<PanelId, Pixels>,
    over_rail: bool,
    over_panel: bool,
    pending: Option<Task<()>>,
    resizing: Rc<Cell<bool>>,
    /// Distance from the pointer to the panel edge when a resize began.
    grab: Pixels,
    center: Rc<Cell<Bounds<Pixels>>>,
    /// The slide-out's margins from the last render: the dock's outer inset
    /// along the rail, and the gap on the rail's side.
    margins: Cell<(Pixels, Pixels)>,
    /// Drops of sidebar tabs on the dock; taken on the first render, which
    /// has the window the docking needs.
    dock_events: Option<Subscription>,
    focus_mode: SidebarFocus,
    /// Focus from before the overlay opened, for `TakeAndRestore`.
    restore: Option<FocusHandle>,
    /// The panel that just closed while `restore` waits for the next render,
    /// which has the window to move focus.
    closed_focus: Option<FocusHandle>,
    /// Overrides the theme's panel corner radius (e.g. square for a
    /// minimal dock). `None` follows the theme.
    panel_radius: Option<Pixels>,
    /// The host's stable name for a panel, which is how a saved layout names
    /// it: a `PanelId` does not survive the process.
    keys: HashMap<PanelId, SharedString>,
    /// Entries a restore could not provide, kept in rail order so the next
    /// save writes them back.
    missing: Vec<SidebarEntry>,
    /// The missing entry whose placeholder is open, by index into `missing`.
    missing_open: Option<usize>,
}

/// How a sidebar panel takes keyboard focus when it slides out (Lace's
/// `SideBarFocusBehavior`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarFocus {
    /// Focus the panel, and give focus back where it was once it hides.
    #[default]
    TakeAndRestore,
    /// Focus the panel and leave focus wherever it ends up.
    TakeOnly,
    /// Leave focus alone; the panel gets it only when clicked.
    NoTransfer,
}

impl SidebarFocus {
    pub const ALL: [SidebarFocus; 3] = [Self::TakeAndRestore, Self::TakeOnly, Self::NoTransfer];

    pub fn label(self) -> &'static str {
        match self {
            Self::TakeAndRestore => "Take Focus & Restore",
            Self::TakeOnly => "Take Focus Only",
            Self::NoTransfer => "No Focus Transfer",
        }
    }
}

impl Sidebars {
    /// Wrap `area` with rails and on-demand full-width bands, and install
    /// the pin button and pane drop handlers on `skin`.
    pub fn new(area: Entity<DockArea>, skin: &GeometryDockSkin, cx: &mut Context<Self>) -> Self {
        skin.set_pin_target(Some(Rc::new(SidebarPin(cx.weak_entity()))), cx);
        skin.enable_managed_drag();
        let dock_style_changed = cx.observe(&area, |_, _, cx| cx.notify());
        Self {
            area,
            bands: [None, None],
            skin: skin.clone(),
            _dock_style_changed: dock_style_changed,
            pinnable: HashMap::new(),
            pinned: Vec::new(),
            open: None,
            slide: None,
            peek: false,
            maximized: false,
            extents: HashMap::new(),
            over_rail: false,
            over_panel: false,
            pending: None,
            resizing: Rc::new(Cell::new(false)),
            grab: px(0.),
            center: Rc::new(Cell::new(Bounds::default())),
            margins: Cell::new((INSET, INSET)),
            dock_events: None,
            focus_mode: SidebarFocus::default(),
            restore: None,
            closed_focus: None,
            panel_radius: None,
            keys: HashMap::new(),
            missing: Vec::new(),
            missing_open: None,
        }
    }

    /// Override the slide-out panel's corner radius; `None` follows the
    /// theme. Use it to match a dock style with its own `panel_radius`.
    pub fn set_panel_radius(&mut self, radius: Option<Pixels>, cx: &mut Context<Self>) {
        self.panel_radius = radius;
        cx.notify();
    }

    /// The centre-only dock for a band, once it has been used or restored.
    pub fn band_area(&self, edge: BandEdge) -> Option<&Entity<DockArea>> {
        Some(&self.bands[edge.index()].as_ref()?.area)
    }

    /// The last painted group frame containing a pane in the given band.
    pub fn band_pane_bounds(&self, edge: BandEdge, panel: PanelId, cx: &App) -> Option<Bounds<Pixels>> {
        let area = self.band_area(edge)?.read(cx);
        let node = area.layout(DockPlacement::Center)?.find_panel_node(panel)?;
        crate::floating::group_bounds(node)
    }

    fn ensure_band(
        &mut self,
        edge: BandEdge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DockArea> {
        if let Some(area) = self.band_area(edge) {
            return area.clone();
        }
        let main_id = self.area.read(cx).id();
        let version = self.area.read(cx).version();
        let mut skin = None;
        let area = cx.new(|cx| {
            let renderer = self.skin.band_skin(cx);
            skin = Some(renderer.clone());
            let mut area = DockArea::new(format!("{main_id}:band:{edge:?}"), version, window, cx)
                .with_renderer(renderer);
            area.set_center_emptiable(true, window, cx);
            area
        });
        self.bands[edge.index()] = Some(EdgeBand {
            area: area.clone(),
            skin: skin.expect("band installed its dock skin"),
            height: BAND_HEIGHT,
            _events: cx.subscribe_in(&area, window, Self::on_dock_event),
        });
        area
    }

    /// Save both bands independently of the main dock and the pinned rails.
    pub fn save_bands(&self, cx: &App) -> DockBandsState {
        let [top, bottom] = self.bands.each_ref().map(|band| band.as_ref()?.save(cx));
        DockBandsState { top, bottom }
    }

    /// Restore the bands, rebuilding their panes through the dock's registry.
    /// An absent band clears any panes currently on that edge.
    pub fn load_bands(
        &mut self,
        state: DockBandsState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (edge, saved) in BandEdge::ALL.into_iter().zip([state.top, state.bottom]) {
            if let Some(saved) = saved {
                let area = self.ensure_band(edge, window, cx);
                self.bands[edge.index()].as_mut().expect("band was created").height = saved.height;
                area.update(cx, |area, cx| {
                    // A band's centre fills its full width. Only that tree
                    // belongs in a band, even in a hand-edited state.
                    let mut dock = saved.dock;
                    dock.left_dock = None;
                    dock.right_dock = None;
                    dock.bottom_dock = None;
                    area.load(dock, window, cx).ok();
                });
            } else if let Some(band) = &mut self.bands[edge.index()] {
                band.height = BAND_HEIGHT;
                band.area.update(cx, |area, cx| area.set_center(DockLayout::h_split(), window, cx));
            }
        }
        cx.notify();
    }

    pub(crate) fn dock_areas(&self) -> impl Iterator<Item = (Option<BandEdge>, &Entity<DockArea>)> {
        std::iter::once((None, &self.area)).chain(
            BandEdge::ALL.into_iter().filter_map(|edge| Some((Some(edge), self.band_area(edge)?))),
        )
    }

    pub(crate) fn panel_home(
        &self,
        panel: PanelId,
        cx: &App,
    ) -> Option<(Entity<DockArea>, DockSpot)> {
        self.dock_areas().find_map(|(band, area)| {
            let mut spot = DockSpot::of(area.read(cx), panel)?;
            spot.band = band;
            Some((area.clone(), spot))
        })
    }

    pub(crate) fn home_area(
        &mut self,
        band: Option<BandEdge>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DockArea> {
        match band {
            Some(edge) => self.ensure_band(edge, window, cx),
            None => self.area.clone(),
        }
    }

    fn on_dock_event(
        &mut self,
        area: &Entity<DockArea>,
        event: &DockEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DockEvent::LayoutChanged if area != &self.area => cx.notify(),
            DockEvent::DragDrop { item, target } => {
                if let Some(drag) = item.value().downcast_ref::<SidebarDrag>() {
                    self.dock_pinned_at(area, drag.panel, *target, window, cx);
                } else if let Some(drag) = item.value().downcast_ref::<AreaDrag>() {
                    let node = target.node();
                    let tab = drag.tab.take();
                    if drag.source == node && tab.is_none()
                        && (target.placement().is_none()
                            || self.only_tab(area, node, cx))
                    {
                        return;
                    }
                    let insert = match (tab, target.placement()) {
                        (None, Some(placement)) => InsertTarget::Split { node, placement, size: None },
                        (tab, _) => {
                            let TabDrop { ix, activate } = tab.unwrap_or(TabDrop { ix: None, activate: true });
                            InsertTarget::Tabs { node, ix, activate }
                        }
                    };
                    if let Some(region) = node_region(area.read(cx), node) {
                        self.move_docked(drag.panel, area, region, Some(insert), window, cx);
                    }
                }
            }
            _ => {}
        }
    }

    fn only_tab(&self, area: &Entity<DockArea>, node: NodeId, cx: &App) -> bool {
        let area = area.read(cx);
        node_region(area, node)
            .and_then(|region| area.layout(region)?.find_node(node))
            .is_some_and(|node| match node.kind() {
                PaneRef::Tabs { panels, .. } => panels.iter().filter(|id| {
                    area.panel(**id).is_some_and(|panel| panel.visible(cx))
                }).count() <= 1,
                PaneRef::Split { .. } => false,
            })
    }

    /// Put a pinned panel into the main dock where its sidebar tab landed.
    pub fn dock_at(
        &mut self,
        panel: PanelId,
        target: DropTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dock_pinned_at(&self.area.clone(), panel, target, window, cx);
    }

    fn dock_pinned_at(
        &mut self,
        area: &Entity<DockArea>,
        panel: PanelId,
        target: DropTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let node = target.node();
        let Some(region) = node_region(area.read(cx), node) else {
            return;
        };
        let Some(ix) = self.pinned.iter().position(|p| p.id == panel) else {
            return;
        };
        let pinned = self.pinned.remove(ix);
        if self.open == Some(panel) {
            self.close_overlay(cx);
        }
        let insert = match target.placement() {
            None => InsertTarget::Tabs { node, ix: None, activate: true },
            Some(placement) => InsertTarget::Split { node, placement, size: None },
        };
        area.update(cx, |area, cx| {
            area.add_panel_view(pinned.view, region, None, window, cx);
            if region != DockPlacement::Center && !area.is_dock_open(region) {
                area.toggle_dock(region, window, cx);
            }
            area.move_panel(panel, insert, window, cx);
            area.select_panel(panel, window, cx);
        });
        cx.notify();
    }

    fn move_docked(
        &mut self,
        panel: PanelId,
        dest: &Entity<DockArea>,
        region: DockPlacement,
        insert: Option<InsertTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((source, home)) = self.panel_home(panel, cx) else {
            return;
        };
        let view = source.read(cx).panel(panel).cloned().expect("panel is in its home");
        if source != *dest {
            let Some(remove) = crate::restore::tracked(panel) else {
                return;
            };
            // Only the source removes the view. A move inside one area goes
            // straight to its tree so it does not emit a removal at all.
            source.update(cx, |area, cx| {
                remove(area, window, cx);
                collapse_empty_dock(area, home.placement, window, cx);
            });
        }
        dest.update(cx, |area, cx| {
            if source != *dest || insert.is_none() {
                area.add_panel_view(view, region, None, window, cx);
            }
            if let Some(insert) = insert {
                area.move_panel(panel, insert, window, cx);
            }
            if region != DockPlacement::Center && !area.is_dock_open(region) {
                area.toggle_dock(region, window, cx);
            }
            if !matches!(insert, Some(InsertTarget::Tabs { activate: false, .. })) {
                area.select_panel(panel, window, cx);
            }
        });
        cx.notify();
    }

    /// The size a pinned panel floats at while its tab is dragged: its
    /// overlay's.
    fn float_size(&self, pinned: &Pinned) -> Size<Pixels> {
        let center = self.center.get().size;
        let extent = self.extent(pinned);
        if pinned.edge.vertical() {
            Size {
                width: extent,
                height: (center.height - INSET * 2.).max(MIN_HEIGHT),
            }
        } else {
            Size {
                width: (center.width - INSET * 2.).max(MIN_WIDTH),
                height: extent,
            }
        }
    }

    /// Allow `panel` to be pinned, with `icon` on its sidebar tab. An icon
    /// from [`crate::dock_icons::set_tab_icon`] goes before this one.
    pub fn pinnable<P: BasePanel>(&mut self, panel: &Entity<P>, icon: Option<Icon>) {
        let remove = crate::restore::remover(panel);
        self.pinnable
            .insert(PanelId::from(panel.entity_id()), Pinnable { remove, icon });
    }

    /// Offer the panels the dock holds now for pinning, for after a
    /// `DockArea::load`, which hands back no handles.
    ///
    /// `choose` is asked about each panel not yet pinnable, by
    /// `Panel::panel_name`, and answers with its key and rail icon, or `None`
    /// to leave it alone. Only panels whose builder called
    /// [`crate::restore::track`] can be offered: removing one from the dock
    /// needs that. Returns how many were adopted.
    pub fn adopt(
        &mut self,
        cx: &App,
        mut choose: impl FnMut(&'static str, PanelId) -> Option<(SharedString, Option<Icon>)>,
    ) -> usize {
        let mut adopted = 0;
        let docked: Vec<_> = self.dock_areas()
            .flat_map(|(_, area)| crate::restore::dock_panels(area.read(cx)))
            .collect();
        // A load replaced the panels it rebuilt: forget the entities it threw
        // away, so a key names only the panel that is here now.
        let live: std::collections::HashSet<PanelId> = docked
            .iter()
            .map(|(id, _)| *id)
            .chain(self.pinned.iter().map(|pinned| pinned.id))
            .collect();
        self.pinnable.retain(|id, _| live.contains(id));
        self.keys.retain(|id, _| live.contains(id));
        for (id, view) in docked {
            if self.pinnable.contains_key(&id) {
                continue;
            }
            let Some(remove) = crate::restore::tracked(id) else {
                continue;
            };
            let Some((key, icon)) = choose(view.panel_name(cx), id) else {
                continue;
            };
            self.keys.insert(id, key);
            self.pinnable.insert(id, Pinnable { remove, icon });
            adopted += 1;
        }
        adopted
    }

    /// Whether `panel` sits in a sidebar now.
    pub fn is_pinned(&self, panel: PanelId) -> bool {
        self.pinned.iter().any(|p| p.id == panel)
    }

    /// Move `panel` from the dock into a sidebar: the one matching its dock,
    /// or for the centre the one nearest `at` (window coordinates).
    pub fn pin(
        &mut self,
        panel: PanelId,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_pinned(panel) {
            return;
        }
        let Some(remove) = self.pinnable.get(&panel).map(|p| p.remove.clone()) else {
            return;
        };
        let Some((source, spot)) = self.panel_home(panel, cx) else {
            return;
        };
        let area = source.read(cx);
        let Some(view) = area.panel(panel).cloned() else {
            return;
        };
        let placement = spot.placement;
        let node = area.layout(placement).and_then(|tree| tree.find_panel_node(panel));
        let edge = match (spot.band, placement) {
            (Some(BandEdge::Bottom), _) => SideEdge::Bottom,
            (_, DockPlacement::Left) => SideEdge::Left,
            (_, DockPlacement::Right) => SideEdge::Right,
            (_, DockPlacement::Bottom) => SideEdge::Bottom,
            _ => nearest_edge(at, window.viewport_size()),
        };
        source.update(cx, |area, cx| {
            remove(area, window, cx);
            collapse_empty_dock(area, placement, window, cx);
        });
        self.pinned.push(Pinned {
            id: panel,
            view,
            edge,
            placement,
            node,
            spot,
        });
        cx.notify();
    }

    /// Put a pinned panel back into the dock, into the group it left when
    /// that group still exists.
    pub fn unpin(&mut self, panel: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.pinned.iter().position(|p| p.id == panel) else {
            return;
        };
        let pinned = self.pinned.remove(ix);
        if self.open == Some(panel) {
            self.close_overlay(cx);
        }
        let area = self.home_area(pinned.spot.band, window, cx);
        area.update(cx, |area, cx| {
            // The group it left when it still exists; across a restart, the
            // group at its saved path.
            crate::restore::put_back(
                area,
                pinned.view.clone(),
                pinned.node,
                Some(&pinned.spot),
                pinned.placement,
                window,
                cx,
            );
        });
        cx.notify();
    }

    /// Name `panel` for saved layouts.
    ///
    /// The key is the host's, and is what a saved entry holds: a `PanelId`
    /// only lasts as long as the entity does, so it cannot name a panel in a
    /// file that outlives the process. Panels with no key are left out of
    /// [`Sidebars::save`].
    pub fn key(&mut self, panel: PanelId, key: impl Into<SharedString>) {
        self.keys.insert(panel, key.into());
    }

    /// The key a panel is saved under.
    pub fn key_of(&self, panel: PanelId) -> Option<&SharedString> {
        self.keys.get(&panel)
    }

    /// The panel saved under `key`, pinned or not.
    pub fn keyed_panel(&self, key: &str) -> Option<PanelId> {
        self.keys
            .iter()
            .filter(|(_, k)| k.as_ref() == key)
            .map(|(id, _)| *id)
            // A key can outlive a load that replaced its entity: prefer
            // the one the sidebars or the dock still hold.
            .find(|id| self.is_pinned(*id) || self.pinnable.contains_key(id))
    }

    /// The pinned panels, key and id, in rail order. Panels with no key are
    /// left out, as they are left out of a save.
    pub fn pinned_keys(&self) -> impl Iterator<Item = (&str, PanelId)> {
        self.pinned
            .iter()
            .filter_map(|pinned| Some((self.keys.get(&pinned.id)?.as_ref(), pinned.id)))
    }

    /// The pinned panels as a saved state, in rail order, missing entries
    /// included so they survive another save.
    pub fn save(&self, cx: &App) -> SidebarsState {
        let pinned: Vec<PinnedEntry> = self
            .pinned
            .iter()
            .map(|pinned| {
                // A group that still exists is described as it sits now, so a
                // layout edited since the pin saves the group's new path.
                let area = pinned.spot.band.and_then(|band| self.band_area(band)).unwrap_or(&self.area);
                let path = pinned
                    .node
                    .and_then(|node| {
                        crate::restore::group_path(area.read(cx).layout(pinned.placement)?, node)
                    })
                    .unwrap_or_else(|| pinned.spot.path.clone());
                PinnedEntry {
                    id: pinned.id,
                    edge: pinned.edge,
                    extent: self.extents.get(&pinned.id).copied(),
                    placement: pinned.placement,
                    band: pinned.spot.band,
                    node: pinned.node.map(|node| node.as_u64()),
                    path,
                    tab: pinned.spot.tab,
                }
            })
            .collect();
        sidebars_state(&pinned, &self.keys, self.open, &self.missing)
    }

    /// The entries a restore could not provide: panels the host does not have
    /// (an extension that is not installed). Their rail tabs show a
    /// placeholder, and [`Sidebars::save`] writes them back unchanged.
    pub fn missing(&self) -> &[SidebarEntry] {
        &self.missing
    }

    /// Pin the saved entries `resolve` can provide, and keep the rest as
    /// missing entries.
    ///
    /// `resolve` maps a host key to the panel view behind it, or `None` when
    /// this build has no such panel. A restored entry has no group of its
    /// own, so unpinning it lands it in the first group of its region. The
    /// entries the sidebars already hold are left alone.
    pub fn restore(
        &mut self,
        state: &SidebarsState,
        resolve: &mut PanelResolver<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RestoreReport {
        let mut report = RestoreReport::default();
        self.missing.clear();
        self.missing_open = None;
        self.open = None;
        self.peek = false;
        for entry in &state.entries {
            let held = self.pinned.iter().any(|pinned| {
                self.keys
                    .get(&pinned.id)
                    .is_some_and(|key| key.as_ref() == entry.key)
            });
            if held {
                report.skipped.push(entry.key.clone());
                continue;
            }
            let Some(view) = resolve(&entry.key, window, cx) else {
                // Kept in place: a layout missing one panel is still the
                // layout, and the entry comes back when the panel does.
                self.missing.push(entry.clone());
                if entry.open {
                    self.missing_open = Some(self.missing.len() - 1);
                }
                report.missing.push(entry.key.clone());
                continue;
            };
            let id = view.panel_id(cx);
            self.keys.insert(id, entry.key.as_str().into());
            if let Some(extent) = entry.extent {
                self.extents.insert(id, extent);
            }
            self.pinned.push(Pinned {
                id,
                view,
                edge: entry.edge,
                placement: entry.origin.placement,
                node: None,
                spot: entry.origin.spot(),
            });
            if entry.open {
                self.open = Some(id);
            }
            report.restored.push(entry.key.clone());
        }
        cx.notify();
        report
    }

    /// Drop a missing entry, so a rewrite of the layout stops carrying it.
    pub fn forget_missing(&mut self, key: &str, cx: &mut Context<Self>) {
        self.missing.retain(|entry| entry.key != key);
        self.missing_open = None;
        cx.notify();
    }

    /// Replace a missing entry with the panel it names, once the host can
    /// provide it.
    pub fn replace_missing(
        &mut self,
        key: &str,
        view: Arc<dyn PanelView>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(ix) = self.missing.iter().position(|entry| entry.key == key) else {
            return false;
        };
        let entry = self.missing.remove(ix);
        if self.missing_open == Some(ix) {
            self.missing_open = None;
        }
        let id = view.panel_id(cx);
        self.keys.insert(id, key.into());
        if let Some(extent) = entry.extent {
            self.extents.insert(id, extent);
        }
        self.pinned.push(Pinned {
            id,
            view,
            edge: entry.edge,
            placement: entry.origin.placement,
            node: None,
            spot: entry.origin.spot(),
        });
        cx.notify();
        true
    }

    /// Slide `panel`'s overlay out. A peek hides again on its own.
    pub fn open(&mut self, panel: PanelId, peek: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pinned) = self.pinned.iter().find(|p| p.id == panel) else {
            return;
        };
        if self.open != Some(panel) {
            if !self.slide.as_ref().is_some_and(|slide| slide.panel == panel && slide.to == 0.0) {
                self.maximized = false;
            }
            let now = Instant::now();
            let from = self.slide.as_ref().filter(|slide| slide.panel == panel)
                .map_or(0.0, |slide| slide.progress(now));
            self.slide = Some(Slide { panel, from, to: 1.0, started: now });
        }
        let handle = pinned.view.focus_handle(cx);
        self.open = Some(panel);
        self.peek = peek;
        self.pending = None;
        self.closed_focus = None;
        // As in Lace, a peek takes focus too: the panel is meant to be used
        // straight away, and focus does not keep it open.
        if self.focus_mode != SidebarFocus::NoTransfer {
            if self.focus_mode == SidebarFocus::TakeAndRestore && self.restore.is_none() {
                let inside = self
                    .pinned
                    .iter()
                    .any(|p| p.view.focus_handle(cx).contains_focused(window, cx));
                self.restore = window.focused(cx).filter(|_| !inside);            }
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    /// How opening a sidebar panel moves keyboard focus.
    pub fn focus_behavior(&self) -> SidebarFocus {
        self.focus_mode
    }

    pub fn set_focus_behavior(&mut self, mode: SidebarFocus, cx: &mut Context<Self>) {
        self.focus_mode = mode;
        if mode != SidebarFocus::TakeAndRestore {
            self.restore = None;
        }
        cx.notify();
    }

    /// Give focus back to where it was before the overlay opened, once the
    /// overlay is gone, unless the user has put it somewhere else since.
    fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(closed) = self.closed_focus.take() else {
            return;
        };
        let Some(previous) = self.restore.take() else {
            return;
        };
        let elsewhere = window.focused(cx).is_some()
            && !closed.is_focused(window)
            && !closed.contains_focused(window, cx);
        if !elsewhere {
            window.focus(&previous, cx);
        }
    }

    /// Slide the open overlay back in.
    pub fn close_overlay(&mut self, cx: &mut Context<Self>) {
        if self.restore.is_some() {
            self.closed_focus = self.open_pinned().map(|p| p.view.focus_handle(cx));
            if self.closed_focus.is_none() {
                self.restore = None;
            }
        }
        if let Some(panel) = self.open.take() {
            let now = Instant::now();
            let from = self.slide.as_ref().filter(|slide| slide.panel == panel)
                .map_or(1.0, |slide| slide.progress(now));
            self.slide = Some(Slide { panel, from, to: 0.0, started: now });
        }
        self.missing_open = None;
        self.peek = false;
        self.over_panel = false;
        self.pending = None;
        cx.notify();
    }

    /// Close a pinned panel for good (the title bar's ✕).
    fn close_pinned(&mut self, panel: PanelId, cx: &mut Context<Self>) {
        if self.open == Some(panel) {
            self.close_overlay(cx);
        }
        self.pinned.retain(|p| p.id != panel);
        cx.notify();
    }

    fn schedule(
        &mut self,
        delay: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.pending = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update_in(cx, |this, window, cx| then(this, window, cx)).ok();
        }));
    }

    /// Hide a peeked overlay after the grace delay, unless the pointer came
    /// back to it by then. Focus does not count: a peek takes focus itself.
    fn schedule_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_none() || !self.peek {
            return;
        }
        self.schedule(HIDE_DELAY, window, cx, |this, _, cx| {
            if this.peek && !this.over_panel && !this.over_rail {
                this.close_overlay(cx);
            }
        });
    }

    fn open_pinned(&self) -> Option<&Pinned> {
        let open = self.open?;
        self.pinned.iter().find(|p| p.id == open)
    }

    fn tab_hovered(&mut self, panel: PanelId, hovered: bool, window: &mut Window, cx: &mut Context<Self>) {
        if hovered {
            // A panel opened by click stays put; hovering other tabs only
            // switches between peeks.
            if self.open == Some(panel) || (self.open.is_some() && !self.peek) {
                self.pending = None;
                return;
            }
            self.schedule(SHOW_DELAY, window, cx, move |this, window, cx| {
                if this.over_rail {
                    this.open(panel, true, window, cx);
                }
            });
        } else {
            self.pending = None;
            self.schedule_hide(window, cx);
        }
    }

    fn tab_clicked(&mut self, panel: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == Some(panel) && !self.peek {
            self.close_overlay(cx);
        } else {
            self.open(panel, false, window, cx);
        }
    }

    fn extent(&self, pinned: &Pinned) -> Pixels {
        let center = self.center.get().size;
        let (default, min, room) = if pinned.edge.vertical() {
            (px(300.), MIN_WIDTH, center.width)
        } else {
            (px(220.), MIN_HEIGHT, center.height)
        };
        // The slide-out sits `side` from its rail and must keep the dock's
        // outer inset (`lead`) at the far edge, as a docked pane does.
        let (lead, side) = self.margins.get();
        let room = room - lead - side;
        if self.maximized {
            return room.max(min);
        }
        let wanted = self.extents.get(&pinned.id).copied().unwrap_or(default);
        wanted.min(room - MIN_CENTER_GAP).max(min)
    }

    fn resize_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(pinned) = self.open_pinned() else {
            return;
        };
        let center = self.center.get();
        let side = self.margins.get().1;
        let extent = match pinned.edge {
            SideEdge::Left => position.x - center.left() - side,
            SideEdge::Right => center.right() - position.x - side,
            SideEdge::Bottom => center.bottom() - position.y - side,
        } + self.grab;
        let id = pinned.id;
        self.maximized = false;
        self.extents.insert(id, extent);
        cx.notify();
    }

    fn rail(
        &self,
        edge: SideEdge,
        style: SidebarStyle,
        lead: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut tabs: Vec<AnyElement> = Vec::new();
        for pinned in self.pinned.iter().filter(|p| p.edge == edge) {
            tabs.push(self.tab(pinned, style, window, cx));
        }
        // Entries the host cannot provide keep their tab, so the rail shows
        // what the layout is still holding.
        for (ix, entry) in self.missing.iter().enumerate() {
            if entry.edge == edge {
                tabs.push(self.missing_tab(ix, entry, style, window, cx));
            }
        }
        if tabs.is_empty() {
            return None;
        }
        let highlight = crate::floating::DropOverlayStyle::current(cx).frame;
        let rail = div()
            .id(SharedString::from(format!("lace-sidebar-rail:{edge:?}")))
            .flex()
            .flex_none()
            .gap(if style.pill { PILL_GAP } else { px(2.) })
            .bg(style.rail_bg)
            .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                this.over_rail = *hovered;
                if !*hovered {
                    this.schedule_hide(window, cx);
                }
            }))
            // The rail lights up while a pane hovers it as a drop target.
            .drag_over::<DragPanel>(move |this, _, _, _| this.bg(highlight))
            .drag_over::<AnyDrag>(move |this, _, _, cx| {
                if resize_drag(cx) { this } else { this.bg(highlight) }
            })
            .on_drop(cx.listener(move |this, drag: &DragPanel, window, cx| {
                this.drop_on_rail(drag.panel(), edge, window, cx);
            }))
            .on_drop(cx.listener(move |this, drag: &AnyDrag, window, cx| {
                let panel = drag.value().downcast_ref::<SidebarDrag>().map(|drag| drag.panel)
                    .or_else(|| drag.value().downcast_ref::<AreaDrag>().map(|drag| drag.panel));
                if let Some(panel) = panel {
                    this.drop_on_rail(panel, edge, window, cx);
                }
            }));
        let rail = if edge.vertical() {
            // The first tab starts where the panes do (the dock's outer inset).
            rail.w(style.rail).h_full().flex_col().items_center().pt(lead).pb(INSET)
        } else {
            rail.h(style.rail).w_full().flex_row().items_center().pl(lead).pr(INSET)
        };
        // Tabs sit 1 px further from the window edge: padding the outer side
        // by the tab's 2 px slack moves the centred tab over by 1 px.
        let rail = match edge {
            SideEdge::Left => rail.pl(INSET),
            SideEdge::Right => rail.pr(INSET),
            SideEdge::Bottom => rail.pb(INSET),
        };
        Some(rail.children(tabs).into_any_element())
    }

    fn drop_on_rail(&mut self, panel: PanelId, edge: SideEdge, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_pinned(panel) {
            self.pin(panel, None, window, cx);
        }
        if let Some(pinned) = self.pinned.iter_mut().find(|pinned| pinned.id == panel) {
            pinned.edge = edge;
            cx.notify();
        }
    }

    fn tab(&self, pinned: &Pinned, style: SidebarStyle, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = pinned.id;
        let edge = pinned.edge;
        let active = self.open == Some(id);
        let text_color = if active { style.tab_text_active } else { style.tab_text };
        let name = panel_name(&pinned.view, cx);
        let icon = tab_icon(id, cx).or_else(|| self.pinnable.get(&id).and_then(|p| p.icon.clone()));
        let thickness = rail_tab_thickness(style);

        let text = window.text_style();
        let font_size = TEXT_SIZE.to_pixels(window.rem_size());
        let family = svg_family(&text.font_family);
        let width = window
            .text_system()
            .shape_line(
                name.clone(),
                font_size,
                &[TextRun {
                    len: name.len(),
                    font: font(family.clone()),
                    color: text_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
            .width
            .ceil();

        let icon_el = icon.map(|icon| icon.size(rems(1.)).flex_none().text_color(text_color));
        let label: AnyElement = if edge.vertical() {
            let length = width + px(2.);
            svg()
                .data(&vertical_label(&name, &family, f32::from(font_size), f32::from(thickness), f32::from(length)))
                .w(thickness)
                .h(length)
                .flex_none()
                .text_color(text_color)
                .into_any_element()
        } else {
            div()
                .text_color(text_color)
                .whitespace_nowrap()
                .text_size(font_size)
                .child(name.clone())
                .into_any_element()
        };

        let outline = style.outline_for(active, false);
        let hover_outline = style.outline_for(active, true);
        let is_light = !cx.theme().mode.is_dark();
        let level = crate::modern::Elevation::Raised;
        let active_shadows = if style.pill {
            crate::skin::elevation_shadows(level, is_light, 1.0, cx)
        } else {
            Vec::new()
        };
        let hover_shadows = if style.pill {
            crate::skin::elevation_shadows(level, is_light, PILL_HOVER_SHADOW, cx)
        } else {
            Vec::new()
        };
        let hover_shadows_for_style = hover_shadows.clone();
        let pill_line = style.pill.then(|| style.pill_outline(&crate::edge_tabs::TabEdgeStyle::current(cx)));
        let border_width = pill_line.map_or(style.outline, |line| line.width);
        let border_color = if let Some(line) = pill_line {
            if active { line.active } else { line.normal }
        } else {
            outline.unwrap_or(gpui_kit::gpui::transparent_black())
        };
        let hover_border = match pill_line {
            Some(line) => Some(line.hover),
            None => hover_outline.filter(|_| style.outline > px(0.)),
        };
        let mut tab = div()
            .id(SharedString::from(format!("lace-sidebar-tab:{}", id.as_u64())))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .when(active, |this| this.bg(style.tab_bg_active))
            .when(active && !active_shadows.is_empty(), |this| this.shadow(active_shadows.clone()))
            .when(border_width > px(0.), |this| {
                this.border(border_width).border_color(border_color)
            })
            // GPUI allows a single hover style per element, so the hover fill,
            // outline and pill shadow are set in one call.
            .when(!active, |this| {
                let hover_shadow = hover_shadows_for_style.clone();
                this.hover(move |s| {
                    let s = s.bg(linear_gradient(
                        90.,
                        linear_color_stop(style.tab_bg_hover, 0.),
                        linear_color_stop(style.tab_bg_hover_end, 1.),
                    ));
                    let s = match hover_border {
                        Some(color) => s.border_color(color),
                        None => s,
                    };
                    if hover_shadow.is_empty() {
                        s
                    } else {
                        s.shadow(hover_shadow.clone())
                    }
                })
            });
        tab = if edge.vertical() {
            tab.w(thickness).flex_col().py(px(11.))
        } else {
            tab.h(thickness).flex_row().px(px(11.))
        };
        tab = round_tab(tab, edge, style, thickness);

        // Lace clips the indicator to the tab and strokes the outline over
        // it, so an outline at least as wide hides it; only the rounded
        // outline shows then. A pill's fill already marks the active tab.
        let covered = outline.is_some() && style.indicator_width <= style.outline;
        tab.when(active && !covered && !style.pill, |this| this.child(indicator(edge, style)))
            .children(icon_el)
            .child(label)
            .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                this.tab_hovered(id, *hovered, window, cx)
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.tab_clicked(id, window, cx)))
            // Dragging the tab lifts the pane out of the sidebar; the dock
            // shows where it would land, and `on_dock_event` docks it there.
            .on_drag(AnyDrag::new(SidebarDrag { panel: id }), {
                let view = pinned.view.clone();
                let size = self.float_size(pinned);
                let me = cx.weak_entity();
                move |_: &AnyDrag, _, _, cx| {
                    cx.stop_propagation();
                    _ = me.update(cx, |this, cx| this.close_overlay(cx));
                    cx.new(|_| FloatingPane::new(view.clone(), size))
                }
            })
            .into_any_element()
    }

    fn overlay(
        &self,
        style: SidebarStyle,
        spacing: DockSpacing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let displayed = self.open.or_else(|| self.slide.as_ref().map(|slide| slide.panel));
        let Some(pinned) = displayed.and_then(|id| self.pinned.iter().find(|p| p.id == id)) else {
            return self.missing_overlay(style, spacing, cx);
        };
        let id = pinned.id;
        let edge = pinned.edge;
        let extent = self.extent(pinned);
        let focused = pinned.view.focus_handle(cx).contains_focused(window, cx);
        let outline = crate::geometry::pane_outline(
            &spacing.dock,
            &crate::edge_tabs::TabEdgeStyle::current(cx),
            focused,
        );
        let name = panel_name(&pinned.view, cx);
        let closable = pinned.view.closable(cx);
        let handle = PanelHandle::of(&pinned.view);
        let padded = handle.is_some_and(|handle| handle.inner_padding(cx));
        let maximized = self.maximized;

        let title = div()
            .id("lace-sidebar-title")
            .on_drag(AnyDrag::new(SidebarDrag { panel: id }), {
                let view = pinned.view.clone();
                let size = self.float_size(pinned);
                let me = cx.weak_entity();
                move |_: &AnyDrag, _, _, cx| {
                    cx.stop_propagation();
                    _ = me.update(cx, |this, cx| this.close_overlay(cx));
                    cx.new(|_| FloatingPane::new(view.clone(), size))
                }
            })
            .flex()
            .flex_none()
            .items_center()
            .h(style.title_height)
            .pl(px(10.))
            .pr(px(6.))
            .gap(scaled(TITLE_BUTTON_GAP, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(FontWeight::BOLD)
                    .text_size(TEXT_SIZE)
                    .text_color(style.title_text)
                    .child(tab_label(tab_icon(id, cx), name)),
            )
            .child(
                chrome_button("lace-sidebar-unpin", DockIcon::Unpin, scaled(TITLE_BUTTON, cx))
                    .tooltip("Unpin from Sidebar")
                    .on_click(cx.listener(move |this, _, window, cx| this.unpin(id, window, cx))),
            )
            .child(
                chrome_button(
                    "lace-sidebar-maximize",
                    if maximized { DockIcon::Restore } else { DockIcon::Maximize },
                    scaled(TITLE_BUTTON, cx),
                )
                .tooltip(if maximized { "Restore" } else { "Maximize" })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.maximized = !this.maximized;
                    cx.notify();
                })),
            )
            .when(closable, |this| {
                this.child(
                    chrome_button("lace-sidebar-close", DockIcon::Close, scaled(TITLE_BUTTON, cx))
                        .tooltip("Close")
                        .on_click(cx.listener(move |this, _, _, cx| this.close_pinned(id, cx))),
                )
            });

        let grip = div()
            .id("lace-sidebar-grip")
            .absolute()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui_kit::gpui::MouseDownEvent, _, cx| {
                    // Keep the edge where it was grabbed instead of jumping
                    // it under the pointer.
                    if let Some(pinned) = this.open_pinned() {
                        let center = this.center.get();
                        let side = this.margins.get().1;
                        let pointer = match pinned.edge {
                            SideEdge::Left => event.position.x - center.left() - side,
                            SideEdge::Right => center.right() - event.position.x - side,
                            SideEdge::Bottom => center.bottom() - event.position.y - side,
                        };
                        this.grab = this.extent(pinned) - pointer;
                    }
                    this.resizing.set(true);
                    // Resizing a peeked panel is working in it: keep it open.
                    this.peek = false;
                    this.pending = None;
                    cx.stop_propagation();
                }),
            );
        // The grip lies wholly inside the panel. Half outside, a press there
        // counted as a click outside the panel, which closes it before the
        // resize could start.
        let grip = match edge {
            SideEdge::Left => grip.top_0().bottom_0().right_0().w(GRIP).cursor_ew_resize(),
            SideEdge::Right => grip.top_0().bottom_0().left_0().w(GRIP).cursor_ew_resize(),
            SideEdge::Bottom => grip.left_0().right_0().top_0().h(GRIP).cursor_ns_resize(),
        };

        let highlight = crate::floating::DropOverlayStyle::current(cx).frame;
        let panel = div()
            .id("lace-sidebar-panel")
            .absolute()
            .occlude()
            // A visible sidebar panel takes drops too: the pane joins this
            // sidebar. Only an existing sidebar does; none is created.
            .drag_over::<DragPanel>(move |this, _, _, _| this.border_2().border_color(highlight))
            .drag_over::<AnyDrag>(move |this, _, _, cx| {
                if resize_drag(cx) { this } else { this.border_2().border_color(highlight) }
            })
            .on_drop(cx.listener(move |this, drag: &DragPanel, window, cx| {
                this.drop_on_rail(drag.panel(), edge, window, cx);
            }))
            .on_drop(cx.listener(move |this, drag: &AnyDrag, window, cx| {
                let panel = drag.value().downcast_ref::<SidebarDrag>().map(|drag| drag.panel)
                    .or_else(|| drag.value().downcast_ref::<AreaDrag>().map(|drag| drag.panel));
                if let Some(panel) = panel {
                    this.drop_on_rail(panel, edge, window, cx);
                }
            }))
            .flex()
            .flex_col()
            .bg(style.panel_bg)
            .rounded(style.panel_radius)
            // The same outline a docked pane draws in this dock style and
            // theme, focus colour included.
            .when_some(outline, |this, outline| {
                this.border(outline.width)
                    .border_color(outline.color.unwrap_or(cx.theme().border))
            })
            .map(|frame| {
                let (strength, blur) = crate::skin::shadow_scale(cx);
                let mut shadows = crate::modern::box_shadows_scaled(
                    crate::modern::Elevation::Overlay,
                    !cx.theme().mode.is_dark(),
                    strength,
                    blur,
                    1.0,
                );
                for (index, shadow) in shadows.iter_mut().enumerate() {
                    let distance = if index == 0 { px(2.) } else { px(4.) };
                    shadow.offset = match edge {
                        SideEdge::Left => gpui_kit::gpui::point(distance, px(0.)),
                        SideEdge::Right => gpui_kit::gpui::point(-distance, px(0.)),
                        SideEdge::Bottom => gpui_kit::gpui::point(px(0.), -distance),
                    };
                    shadow.blur_radius = (if index == 0 { px(6.) } else { px(16.) }) * blur;
                }
                frame.shadow(shadows)
            })
            .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                this.over_panel = *hovered;
                if !*hovered {
                    this.schedule_hide(window, cx);
                }
            }))
            // The pane's handle lives here, as the dock's group holds it for
            // docked panes: a click anywhere in the pane focuses it (unless a
            // focusable element inside takes the click), and keys reach the
            // overlay's Escape.
            .track_focus(&pinned.view.focus_handle(cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    // Working in a peeked panel keeps it open.
                    this.peek = false;
                    cx.notify();
                }),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if !this.over_rail && !this.resizing.get() {
                    this.close_overlay(cx);
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.close_overlay(cx);
                    cx.stop_propagation();
                }
            }))
            .child(title)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(padded, |this| this.px(px(10.)).pb(px(8.)))
                    .child(pinned.view.view()),
            )
            .child(grip);
        let progress = self.slide.as_ref().filter(|slide| slide.panel == id)
            .map_or(1.0, |slide| slide.progress(Instant::now()));
        let offset = (extent + spacing.side) * (1.0 - progress);
        let panel = place(panel, edge, extent, spacing);
        let panel = match edge {
            SideEdge::Left => panel.left(spacing.side - offset),
            SideEdge::Right => panel.right(spacing.side - offset),
            SideEdge::Bottom => panel.bottom(spacing.side - offset),
        };
        Some(panel.into_any_element())
    }

    /// The slide-out for a saved entry the host cannot provide: the same
    /// frame a pane would have, holding the placeholder and the key that is
    /// missing, so the user can see what the layout is waiting for.
    fn missing_overlay(
        &self,
        style: SidebarStyle,
        spacing: DockSpacing,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ix = self.missing_open?;
        let entry = self.missing.get(ix)?.clone();
        let key = entry.key.clone();
        let center = self.center.get().size;
        let room = if entry.edge.vertical() {
            center.width
        } else {
            center.height
        } - self.margins.get().0 - self.margins.get().1;
        let default = if entry.edge.vertical() {
            px(300.)
        } else {
            px(220.)
        };
        let extent = entry
            .extent
            .unwrap_or(default)
            .min((room - MIN_CENTER_GAP).max(MIN_WIDTH.min(MIN_HEIGHT)));

        let title = div()
            .flex()
            .flex_none()
            .items_center()
            .h(style.title_height)
            .pl(px(10.))
            .pr(px(6.))
            .gap(scaled(TITLE_BUTTON_GAP, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(FontWeight::BOLD)
                    .text_size(TEXT_SIZE)
                    .text_color(style.title_text)
                    .child(key.clone()),
            )
            .child(
                chrome_button("lace-sidebar-missing-close", DockIcon::Close, scaled(TITLE_BUTTON, cx))
                    .tooltip("Forget This Entry")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.forget_missing(&key.clone(), cx);
                    })),
            );

        let panel = div()
            .id("lace-sidebar-missing")
            .absolute()
            .occlude()
            .flex()
            .flex_col()
            .bg(style.panel_bg)
            .rounded(style.panel_radius)
            .when(style.panel_border_width > px(0.), |this| {
                this.border(style.panel_border_width)
                    .border_color(style.panel_border)
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if !this.over_rail {
                    this.close_overlay(cx);
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.close_overlay(cx);
                    cx.stop_propagation();
                }
            }))
            .child(title)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(crate::placeholder::missing_panel_view(
                        entry.key.clone(),
                        "The saved layout keeps this entry ready for it.",
                        cx,
                    )),
            );
        Some(place(panel, entry.edge, extent, spacing).into_any_element())
    }

    /// The rail tab of an entry the host cannot provide: the same tab a
    /// pinned panel gets, at the muted colour, opening the placeholder.
    fn missing_tab(
        &self,
        index: usize,
        entry: &SidebarEntry,
        style: SidebarStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let edge = entry.edge;
        let active = self.missing_open == Some(index);
        let text_color = if active {
            style.tab_text_active
        } else {
            // Dimmed: the panel behind this tab is not here.
            style.tab_text.opacity(0.7)
        };
        let name: SharedString = entry.key.clone().into();
        let thickness = rail_tab_thickness(style);
        let font_size = TEXT_SIZE.to_pixels(window.rem_size());
        let label: AnyElement = if edge.vertical() {
            let text = window.text_style();
            let family = svg_family(&text.font_family);
            let width = window
                .text_system()
                .shape_line(
                    name.clone(),
                    font_size,
                    &[TextRun {
                        len: name.len(),
                        font: font(family.clone()),
                        color: text_color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                )
                .width
                .ceil();
            let length = width + px(2.);
            svg()
                .data(&vertical_label(
                    &name,
                    &family,
                    f32::from(font_size),
                    f32::from(thickness),
                    f32::from(length),
                ))
                .w(thickness)
                .h(length)
                .flex_none()
                .text_color(text_color)
                .into_any_element()
        } else {
            div()
                .text_color(text_color)
                .whitespace_nowrap()
                .text_size(font_size)
                .child(name.clone())
                .into_any_element()
        };

        let active_shadows = if style.pill {
            let is_light = !cx.theme().mode.is_dark();
            crate::skin::elevation_shadows(
                crate::modern::Elevation::Raised,
                is_light,
                1.0,
                cx,
            )
        } else {
            Vec::new()
        };
        let pill_line = style.pill.then(|| style.pill_outline(&crate::edge_tabs::TabEdgeStyle::current(cx)));
        let mut tab = div()
            .id(SharedString::from(format!("lace-sidebar-missing:{index}")))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .when(active, |this| this.bg(style.tab_bg_active))
            .when(active && !active_shadows.is_empty(), |this| this.shadow(active_shadows.clone()))
            .when_some(pill_line, |this, line| {
                let color = if active { line.active } else { line.normal };
                this.when(line.width > px(0.), |this| {
                    this.border(line.width).border_color(color)
                })
            })
            .child(label);
        tab = if edge.vertical() {
            tab.w(thickness).flex_col().py(px(11.))
        } else {
            tab.h(thickness).flex_row().px(px(11.))
        };
        tab = round_tab(tab, edge, style, thickness);
        tab.on_click(cx.listener(move |this, _, _, cx| {
            this.missing_open = Some(index);
            this.open = None;
            this.slide = None;
            this.peek = false;
            cx.notify();
        }))
        .into_any_element()
    }
}

/// Sit a slide-out where a docked pane would: the dock's outer inset along
/// the rail, the pane-to-rail gap on the rail's side.
fn place<E: gpui_kit::gpui::Styled>(panel: E, edge: SideEdge, extent: Pixels, spacing: DockSpacing) -> E {
    let (lead, side) = (spacing.lead, spacing.side);
    match edge {
        SideEdge::Left => panel.left(side).top(lead).bottom(lead).w(extent),
        SideEdge::Right => panel.right(side).top(lead).bottom(lead).w(extent),
        SideEdge::Bottom => panel.left(lead).right(lead).bottom(side).h(extent),
    }
}

impl Render for Sidebars {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(slide) = &self.slide {
            if slide.started.elapsed() >= SLIDE_DURATION {
                self.slide = None;
            } else {
                window.on_next_frame(|window, _| window.refresh());
            }
        }
        if self.dock_events.is_none() {
            let area = self.area.clone();
            self.dock_events = Some(cx.subscribe_in(&area, window, Self::on_dock_event));
        }
        if self.open.is_none() {
            self.restore_focus(window, cx);
        }
        let dock = self.skin.effective_style(cx);
        let mut style = SidebarStyle::current(cx);
        // The slide-out panel is shaped like a docked pane unless overridden.
        style.panel_radius = self.panel_radius.unwrap_or(dock.panel.corner_radius);
        // Line the rails up with the dock: a rail tab starts as far from the
        // top as the panes do, and sits as far from its neighbouring pane as
        // panes sit from each other.
        let lead = dock.gap.outer;
        let left = self.rail(SideEdge::Left, style, lead, window, cx);
        let right = self.rail(SideEdge::Right, style, lead, window, cx);
        let bottom = self.rail(SideEdge::Bottom, style, lead, window, cx);
        let pad = (dock.gap.width - RAIL_SLACK).max(px(0.));
        let [left_pad, right_pad, bottom_pad] =
            [left.is_some(), right.is_some(), bottom.is_some()].map(|on| on.then_some(pad));
        let [top_band, bottom_band] = self.bands.each_ref().map(|band| {
            band.as_ref().filter(|band| band.visible(cx))
        });
        let top_shown = top_band.is_some();
        let bottom_shown = bottom_band.is_some();
        self.skin.set_frame_padding(
            [left_pad, right_pad, if bottom_shown { Some(px(0.)) } else { bottom_pad }, top_shown.then_some(px(0.))],
            cx,
        );
        if let Some(band) = top_band {
            band.skin.set_frame_padding([left_pad, right_pad, Some(px(0.)), None], cx);
        }
        if let Some(band) = bottom_band {
            band.skin.set_frame_padding([left_pad, right_pad, bottom_pad, Some(px(0.))], cx);
        }
        let seam = dock.gap.width;
        let measured = self.center.get().size.height;
        let height = if measured > px(0.) { measured } else { window.viewport_size().height };
        let space = height - seam * (u8::from(top_shown) + u8::from(bottom_shown)) as f32;
        let heights = edge_bands::band_heights([top_band, bottom_band].map(|band| {
            band.map(|band| band.height)
        }), space);
        let mut band_element = |edge: BandEdge, band: &EdgeBand| {
            let pane = div()
                .w_full()
                .flex_none()
                .h(heights[edge.index()])
                .child(band.area.clone());
            let splitter = edge_bands::seam(
                edge, &band.skin, seam,
                left_pad.unwrap_or(lead), right_pad.unwrap_or(lead), cx,
            );
            match edge {
                BandEdge::Top => div().flex().flex_col().flex_none().child(pane).child(splitter),
                BandEdge::Bottom => div().flex().flex_col().flex_none().child(splitter).child(pane),
            }
        };
        let top = top_band.map(|band| band_element(BandEdge::Top, band));
        let bottom_band = bottom_band.map(|band| band_element(BandEdge::Bottom, band));
        let spacing = DockSpacing { dock, lead, side: pad };
        self.margins.set((lead, pad));
        let overlay = self.overlay(style, spacing, window, cx);
        let center_cell = self.center.clone();
        let workspace = cx.weak_entity();
        let resizing = self.resizing.clone();
        let me = cx.weak_entity();

        let center = div()
            .relative()
            .overflow_hidden()
            .flex_1()
            .min_h_0()
            .size_full()
            .flex()
            .flex_col()
            .children(top)
            .child(div().relative().flex_1().min_h_0().child(self.area.clone()))
            .children(bottom_band)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let previous = center_cell.replace(bounds);
                        if (top_shown || bottom_shown) && previous.size.height != bounds.size.height {
                            _ = workspace.update(cx, |_, cx| cx.notify());
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .children(overlay)
            .when(cx.has_active_drag() && !resize_drag(cx), |this| {
                this.children(self.edge_targets(cx))
            });

        div()
            .size_full()
            .flex()
            .flex_row()
            .children(left)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(center)
                    .children(bottom),
            )
            .children(right)
            .when(self.resizing.get(), |this| {
                this.child(
                    canvas(
                        |_, _, _| {},
                        move |_, _, window, _| {
                            let weak = me.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                                _ = weak.update(cx, |this, cx| this.resize_to(event.position, cx));
                            });
                            let weak = me.clone();
                            let resizing = resizing.clone();
                            window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                                resizing.set(false);
                                _ = weak.update(cx, |_, cx| cx.notify());
                            });
                        },
                    )
                    .absolute()
                    .size_full(),
                )
            })
    }
}

/// Whether the active drag is a splitter or band resize rather than a pane:
/// those handles carry a resize cursor, which GPUI keeps on the drag.
fn resize_drag(cx: &App) -> bool {
    use gpui_kit::gpui::CursorStyle::*;
    matches!(
        cx.active_drag_cursor_style(),
        Some(
            ResizeLeftRight
                | ResizeUpDown
                | ResizeColumn
                | ResizeRow
                | ResizeLeft
                | ResizeRight
                | ResizeUp
                | ResizeDown
                | ResizeUpLeftDownRight
                | ResizeUpRightDownLeft
        )
    )
}

/// How far an edge target sits in from the dock's edge.
const EDGE_TARGET_INSET: Pixels = px(10.);

impl Sidebars {
    /// The four window-edge drop targets shown while a pane is dragged: a
    /// drop on one docks the pane outermost on that side of the window,
    /// beside everything already there.
    fn edge_targets(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use crate::floating::{cross_cell, cross_colors, Area, DropOverlayStyle, CELL};
        let colors = cross_colors(&DropOverlayStyle::current(cx), cx);
        let frame = DropOverlayStyle::current(cx).frame;
        let inset = EDGE_TARGET_INSET;
        [
            (Area::Left, Placement::Left),
            (Area::Right, Placement::Right),
            (Area::Top, Placement::Top),
            (Area::Bottom, Placement::Bottom),
        ]
        .into_iter()
        .map(|(area, side)| {
            let cell = cross_cell(area, false, colors)
                .id(SharedString::from(format!("lace-edge-target:{side:?}")))
                .occlude();
            // Centred on its edge, a little in from it.
            let half = CELL * 0.5;
            let cell = match side {
                Placement::Left => cell.left(inset).top(gpui_kit::gpui::relative(0.5)).mt(-half),
                Placement::Right => cell.right(inset).top(gpui_kit::gpui::relative(0.5)).mt(-half),
                Placement::Top => cell.top(inset).left(gpui_kit::gpui::relative(0.5)).ml(-half),
                Placement::Bottom => cell.bottom(inset).left(gpui_kit::gpui::relative(0.5)).ml(-half),
            };
            cell.drag_over::<DragPanel>(move |this, _, _, _| this.bg(frame).opacity(1.))
                .on_drop(cx.listener(move |this, drag: &DragPanel, window, cx| {
                    this.dock_edge(drag.panel(), side, window, cx);
                }))
                .drag_over::<AnyDrag>(move |this, _, _, _| this.bg(frame).opacity(1.))
                .on_drop(cx.listener(move |this, item: &AnyDrag, window, cx| {
                    if let Some(drag) = item.value().downcast_ref::<AreaDrag>() {
                        this.dock_edge(drag.panel, side, window, cx);
                    } else if let Some(drag) = item.value().downcast_ref::<SidebarDrag>() {
                        this.dock_edge(drag.panel, side, window, cx);
                    }
                }))
                .into_any_element()
        })
        .collect()
    }

    /// Dock a pane outermost on the given window edge. Top and bottom use
    /// full-width bands. Moving between areas requires [`crate::restore::track`].
    pub fn dock_edge(
        &mut self,
        panel: PanelId,
        side: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_pinned(panel) && self.panel_home(panel, cx).is_none() {
            return;
        }
        let (dest, region) = match side {
            Placement::Left => (self.area.clone(), DockPlacement::Left),
            Placement::Right => (self.area.clone(), DockPlacement::Right),
            Placement::Top => (self.ensure_band(BandEdge::Top, window, cx), DockPlacement::Center),
            Placement::Bottom => (self.ensure_band(BandEdge::Bottom, window, cx), DockPlacement::Center),
        };
        let insert = dest.read(cx).layout(region)
            .filter(|tree| tree.panels().any(|id| id != panel))
            .map(|tree| InsertTarget::Split { node: tree.root().id(), placement: side, size: None });
        if let Some(ix) = self.pinned.iter().position(|pinned| pinned.id == panel) {
            let pinned = self.pinned.remove(ix);
            if self.open == Some(panel) {
                self.close_overlay(cx);
            }
            dest.update(cx, |area, cx| {
                area.add_panel_view(pinned.view, region, None, window, cx);
                if let Some(insert) = insert {
                    area.move_panel(panel, insert, window, cx);
                }
                if region != DockPlacement::Center && !area.is_dock_open(region) {
                    area.toggle_dock(region, window, cx);
                }
                area.select_panel(panel, window, cx);
            });
            cx.notify();
        } else {
            self.move_docked(panel, &dest, region, insert, window, cx);
        }
    }

    pub(crate) fn resize_band(&mut self, edge: BandEdge, y: Pixels, cx: &mut Context<Self>) {
        let bounds = self.center.get();
        let heights = self.bands.each_ref().map(|band| {
            band.as_ref().filter(|band| band.visible(cx)).map(|band| band.height)
        });
        let seam = self.skin.effective_style(cx).gap.width;
        let height = match edge {
            BandEdge::Top => y - bounds.top(),
            BandEdge::Bottom => bounds.bottom() - y,
        } - seam * 0.5;
        let visible = heights.iter().flatten().count() as f32;
        let space = bounds.size.height - seam * visible;
        let painted = edge_bands::band_heights(heights, space);
        let ix = edge.index();
        if let Some(other) = self.bands[1 - ix].as_mut().filter(|_| heights[1 - ix].is_some()) {
            other.height = painted[1 - ix];
        }
        if let Some(band) = &mut self.bands[ix] {
            band.height = edge_bands::resize_height(height, space, painted[1 - ix]);
            cx.notify();
        }
    }
}

fn node_region(area: &DockArea, node: NodeId) -> Option<DockPlacement> {
    crate::restore::PLACEMENTS.into_iter().find(|region| {
        area.layout(*region).is_some_and(|tree| tree.find_node(node).is_some())
    })
}

fn collapse_empty_dock(
    area: &mut DockArea,
    region: DockPlacement,
    window: &mut Window,
    cx: &mut Context<DockArea>,
) {
    if region != DockPlacement::Center
        && area.is_empty(region, cx)
        && area.is_dock_open(region)
        && area.is_dock_collapsible(region)
    {
        area.toggle_dock(region, window, cx);
    }
}

/// The pin button's way into [`Sidebars`].
struct SidebarPin(WeakEntity<Sidebars>);

impl PinTarget for SidebarPin {
    fn can_pin(&self, panel: PanelId, cx: &App) -> bool {
        self.0
            .upgrade()
            .is_some_and(|sidebars| sidebars.read(cx).pinnable.contains_key(&panel))
    }

    fn pin(&self, panel: PanelId, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        _ = self
            .0
            .update(cx, |sidebars, cx| sidebars.pin(panel, Some(at), window, cx));
    }
}

/// The text a sidebar tab and its overlay show for a panel.
fn panel_name(view: &Arc<dyn PanelView>, cx: &App) -> SharedString {
    PanelHandle::of(view)
        .and_then(|handle| handle.tab_name(cx))
        .unwrap_or_else(|| view.panel_name(cx).into())
}

/// The window edge nearest `at`: a centre panel pins to whichever side of
/// the window its title bar is closest to.
fn nearest_edge(at: Option<Point<Pixels>>, window: gpui_kit::gpui::Size<Pixels>) -> SideEdge {
    let Some(at) = at else {
        return SideEdge::Left;
    };
    let left = at.x;
    let right = window.width - at.x;
    let bottom = window.height - at.y;
    if bottom < left && bottom < right {
        SideEdge::Bottom
    } else if right < left {
        SideEdge::Right
    } else {
        SideEdge::Left
    }
}

/// The accent bar on the open tab, on the edge facing the content (Lace's
/// `indicator_position = "right"`).
fn indicator(edge: SideEdge, style: SidebarStyle) -> impl IntoElement {
    // Round ends, like the dock's rounded splitter bar.
    let bar = div().absolute().bg(style.indicator).rounded(style.indicator_width / 2.);
    match edge {
        SideEdge::Left => bar.top_0().bottom_0().right_0().w(style.indicator_width),
        SideEdge::Right => bar.top_0().bottom_0().left_0().w(style.indicator_width),
        SideEdge::Bottom => bar.left_0().right_0().top_0().h(style.indicator_width),
    }
}

/// A sidebar tab's cross-axis size: the rail thickness minus its inset. Pills
/// keep the regular tab's thickness and padding; only their shape and styling
/// change.
fn rail_tab_thickness(style: SidebarStyle) -> Pixels {
    (style.rail - INSET).max(px(0.))
}

/// A pill sidebar tab's radius: the override if set, else the theme tab
/// radius, held to half the tab's cross-axis size for fully round ends.
fn pill_tab_radius(style: SidebarStyle, thickness: Pixels) -> Pixels {
    crate::edge_tabs::pill_corner(
        style.pill_radius.unwrap_or(style.tab_radius),
        thickness,
    )
}

/// Round a tab per Lace's `sidebar_tab_flat_edge`; the outward side is the
/// one against the window edge. Pills are separate on all sides, with their
/// radius following the pill override or the theme's tab radius and held to
/// half the tab's cross-axis size so large values give fully round ends.
fn round_tab<E: gpui_kit::gpui::Styled>(
    tab: E,
    edge: SideEdge,
    style: SidebarStyle,
    thickness: Pixels,
) -> E {
    if style.pill {
        return tab.rounded(pill_tab_radius(style, thickness));
    }
    let r = style.tab_radius;
    match (style.flat, edge) {
        (SideTabFlat::All, _) => tab,
        (SideTabFlat::None, _) => tab.rounded(r),
        (SideTabFlat::Outward, SideEdge::Left) | (SideTabFlat::Inward, SideEdge::Right) => {
            tab.rounded_tr(r).rounded_br(r)
        }
        (SideTabFlat::Outward, SideEdge::Right) | (SideTabFlat::Inward, SideEdge::Left) => {
            tab.rounded_tl(r).rounded_bl(r)
        }
        (SideTabFlat::Outward, SideEdge::Bottom) => tab.rounded_tl(r).rounded_tr(r),
        (SideTabFlat::Inward, SideEdge::Bottom) => tab.rounded_bl(r).rounded_br(r),
    }
}

/// The family name the SVG renderer can resolve: gpui's `.SystemUIFont`
/// alias means the platform UI face.
fn svg_family(family: &SharedString) -> SharedString {
    if family.starts_with('.') {
        "Segoe UI".into()
    } else {
        family.clone()
    }
}

/// A label turned a quarter clockwise, reading top to bottom as Lace's side
/// tabs do: `thickness` wide, `length` tall, in black (gpui tints it).
fn vertical_label(text: &str, family: &str, size: f32, thickness: f32, length: f32) -> Vec<u8> {
    // After rotate(90) the baseline runs down the box and the glyphs rise
    // towards +x; centre the x-height band (about 0.35em above the baseline).
    let baseline = thickness / 2. - 0.35 * size;
    format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">"#,
            r##"<text transform="translate({x} 0) rotate(90)" font-family="{f}" font-size="{s}" fill="#000">{t}</text>"##,
            "</svg>"
        ),
        w = thickness,
        h = length,
        x = baseline,
        f = xml_escape(family),
        s = size,
        t = xml_escape(text),
    )
    .into_bytes()
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slide_eases_and_reverses_without_jumping() {
        let started = Instant::now();
        let opening = Slide { panel: PanelId::from_u64(1), from: 0.0, to: 1.0, started };
        assert_eq!(opening.progress(started), 0.0);
        assert_eq!(opening.progress(started + SLIDE_DURATION), 1.0);
        let halfway = opening.progress(started + SLIDE_DURATION / 2);
        assert!(halfway > 0.5 && halfway < 1.0);
        let closing = Slide { panel: opening.panel, from: halfway, to: 0.0, started };
        assert_eq!(closing.progress(started), halfway);
        assert_eq!(closing.progress(started + SLIDE_DURATION), 0.0);
    }

    fn keyed(id: u64, key: &str) -> (PanelId, SharedString) {
        (PanelId::from_u64(id), SharedString::from(key.to_string()))
    }

    #[test]
    fn a_sidebar_state_survives_json() {
        let state = SidebarsState {
            version: Some(1),
            entries: vec![
                SidebarEntry {
                    key: "explorer".into(),
                    edge: SideEdge::Left,
                    extent: Some(px(320.)),
                    origin: SidebarOrigin {
                        placement: DockPlacement::Left,
                        band: None,
                        node: Some(7),
                        path: vec![0, 1],
                        tab: Some(2),
                    },
                    open: true,
                },
                SidebarEntry::new("mixer", SideEdge::Bottom),
            ],
        };
        let json = serde_json::to_string(&state).unwrap();
        assert_eq!(serde_json::from_str::<SidebarsState>(&json).unwrap(), state);
        // A hand-written file: the optional fields may be left out.
        let hand = r#"{"entries":[{"key":"mixer","edge":"bottom","origin":{"placement":"bottom"}}]}"#;
        assert_eq!(
            serde_json::from_str::<SidebarsState>(hand).unwrap(),
            SidebarsState::new(vec![SidebarEntry::new("mixer", SideEdge::Bottom)])
        );
    }

    #[test]
    fn save_names_panels_by_key_not_by_id() {
        let mut keys = HashMap::new();
        let (open_id, open_key) = keyed(1, "explorer");
        keys.insert(open_id, open_key);
        let pinned = [
            PinnedEntry {
                id: open_id,
                edge: SideEdge::Left,
                extent: Some(px(280.)),
                placement: DockPlacement::Left,
                band: None,
                node: Some(4),
                path: vec![1],
                tab: Some(0),
            },
            // A pinned panel the host never named cannot go in a file.
            PinnedEntry {
                id: PanelId::from_u64(2),
                edge: SideEdge::Right,
                extent: None,
                placement: DockPlacement::Right,
                band: None,
                node: None,
                path: Vec::new(),
                tab: None,
            },
        ];
        let missing = [SidebarEntry::new("ext.notebook", SideEdge::Bottom)];
        let state = sidebars_state(&pinned, &keys, Some(open_id), &missing);
        assert_eq!(state.entries.len(), 2, "{:?}", state.entries);
        assert_eq!(state.entries[0].key, "explorer");
        assert!(state.entries[0].open);
        assert_eq!(state.entries[0].extent, Some(px(280.)));
        assert_eq!(state.entries[0].origin.node, Some(4));
        assert_eq!(state.entries[0].origin.path, vec![1]);
        assert_eq!(state.entries[0].origin.tab, Some(0));
        // The missing entry keeps its place, after the live ones.
        assert_eq!(state.entries[1].key, "ext.notebook");
    }

    #[test]
    fn a_restore_with_a_missing_panel_keeps_its_entry_through_save() {
        let saved = SidebarsState::new(vec![
            SidebarEntry::new("explorer", SideEdge::Left),
            SidebarEntry::new("ext.notebook", SideEdge::Right),
        ]);
        // What `Sidebars::restore` does with a key the host cannot resolve:
        // pin what it can, keep the rest.
        let (provided, missing) = saved.partition(|key| key != "ext.notebook");
        assert_eq!(provided.len(), 1);
        assert_eq!(missing.len(), 1);
        // ...and a save afterwards writes the kept entry back out, so a
        // round trip through a missing extension does not lose the layout.
        let mut keys = HashMap::new();
        keys.insert(PanelId::from_u64(9), SharedString::from("explorer"));
        let pinned = [PinnedEntry {
            id: PanelId::from_u64(9),
            edge: provided[0].edge,
            extent: None,
            placement: provided[0].origin.placement,
            band: None,
            node: None,
            path: Vec::new(),
            tab: None,
        }];
        let saved_again = sidebars_state(&pinned, &keys, None, &missing);
        assert_eq!(saved_again, saved);
        let json = serde_json::to_string(&saved_again).unwrap();
        assert!(json.contains("ext.notebook"), "{json}");
    }

    #[test]
    fn a_restore_report_says_what_is_missing() {
        let mut report = RestoreReport::default();
        assert!(report.is_complete());
        report.missing.push("ext.notebook".into());
        assert!(!report.is_complete());
    }

    #[test]
    fn vertical_labels_escape_and_size() {
        let svg = String::from_utf8(vertical_label("A & <B>", "Segoe UI", 14., 28., 90.)).unwrap();
        assert!(svg.contains(r#"width="28" height="90""#));
        assert!(svg.contains("A &amp; &lt;B&gt;"));
        assert!(svg.contains("rotate(90)"));
    }

    #[test]
    fn centre_panels_pin_to_the_nearest_edge() {
        let window = gpui_kit::gpui::size(px(1000.), px(800.));
        let at = |x: f32, y: f32| Some(gpui_kit::gpui::point(px(x), px(y)));
        assert_eq!(nearest_edge(at(100., 300.), window), SideEdge::Left);
        assert_eq!(nearest_edge(at(900., 300.), window), SideEdge::Right);
        assert_eq!(nearest_edge(at(500., 750.), window), SideEdge::Bottom);
    }

    #[test]
    fn pill_tabs_use_override_or_theme_radius_and_round_ends() {
        let mut style = SidebarStyle {
            tab_radius: px(6.),
            ..SidebarStyle::default()
        };
        let thickness = rail_tab_thickness(style);
        assert_eq!(pill_tab_radius(style, thickness), px(6.));
        style.pill = true;
        let thickness = rail_tab_thickness(style);
        assert_eq!(thickness, style.rail - INSET);
        assert_eq!(pill_tab_radius(style, thickness), px(6.));
        style.pill_radius = Some(px(100.));
        assert_eq!(pill_tab_radius(style, thickness), thickness / 2.);
    }

    #[test]
    fn pill_outline_uses_rail_and_tab_line_tokens() {
        use crate::edge_tabs::TabEdgeStyle;
        let mut style = SidebarStyle {
            outline: px(2.),
            outline_normal: gpui_kit::gpui::hsla(0.1, 0.2, 0.3, 1.),
            outline_hover: gpui_kit::gpui::hsla(0.2, 0.3, 0.4, 0.5),
            outline_active: gpui_kit::gpui::hsla(0.3, 0.4, 0.5, 1.),
            ..SidebarStyle::default()
        };
        let edges = TabEdgeStyle {
            outline: px(3.),
            outline_color: gpui_kit::gpui::hsla(0.4, 0.1, 0.2, 1.),
            outline_active: gpui_kit::gpui::hsla(0.5, 0.2, 0.3, 1.),
            ..TabEdgeStyle::default()
        };
        let line = style.pill_outline(&edges);
        assert_eq!(line.width, px(2.));
        assert_eq!(line.normal, style.outline_normal);
        assert_eq!(line.hover, style.outline_hover);
        assert_eq!(line.active, style.outline_active);

        // A transparent rail outline falls back to the dock tab line, and a
        // classic rail with no outline takes the indicator thickness.
        style.outline = px(0.);
        style.indicator_width = px(1.5);
        style.outline_normal = gpui_kit::gpui::transparent_black();
        style.outline_hover = gpui_kit::gpui::transparent_black();
        style.outline_active = gpui_kit::gpui::transparent_black();
        let line = style.pill_outline(&edges);
        assert_eq!(line.width, px(1.5));
        assert_eq!(line.normal, edges.outline_color);
        assert_eq!(line.active, edges.outline_active);
        assert_eq!(line.hover, edges.outline_color);
    }

    #[test]
    fn outlines_follow_lace_states() {
        let mut style = SidebarStyle::default();
        assert_eq!(style.outline_for(true, false), None);
        style.outline = px(2.);
        style.outline_active = gpui_kit::gpui::hsla(0.7, 0.8, 0.7, 1.);
        style.outline_hover = gpui_kit::gpui::hsla(0.7, 0.8, 0.7, 0.5);
        assert_eq!(style.outline_for(true, true), Some(style.outline_active));
        assert_eq!(style.outline_for(false, true), Some(style.outline_hover));
        assert_eq!(style.outline_for(false, false), None);
    }
}

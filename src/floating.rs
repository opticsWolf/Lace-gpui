//! Panes in flight, and where they would land.
//!
//! Lace lifts a dragged pane out into a floating window the moment the drag
//! starts, so the whole pane — its tab strip and its content — follows the
//! pointer, and an overlay over the hovered dock area shows where it would
//! land. gpui-kit's dock decides the landing (it hands the skin a
//! [`DropIndicator`]) and leaves the drawing to the skin; this module draws
//! both halves:
//!
//! - [`FloatingPane`] is the drag preview: the pane at its docked size, its
//!   tab strip holding the one dragged tab over the panel's live content,
//!   slightly see-through so the drop targets under it still show.
//! - [`drop_overlay`] is Lace's `DockOverlay`: the region the drop would
//!   take, filled with the theme's translucent overlay colour inside a frame,
//!   and the cross of five targets with the hovered one lit.
//!
//! The preview renders the panel's view a second time rather than a snapshot
//! of its pixels: gpui has no way to capture an element as an image, and a
//! second render costs one more layout of the pane while the drag lasts. The
//! copy gets its own element state, so it opens scrolled to the top.
//!
//! A pane can also *stay* out of the dock: [`FloatingLayer`] draws the panes
//! a host has lifted out, and [`FloatingPanesState`] is the half of a saved
//! layout that [`DockAreaState`](gpui_kit::base::dock::DockAreaState) cannot
//! describe, because a floating pane is not in the dock. Panes are named by
//! the host's key — a `PanelId` does not survive the process — and an entry
//! whose panel is gone keeps its place as a [`crate::placeholder`], so saving
//! again does not throw the layout away.

use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

use gpui_kit::base::dock::{
    AnyDrag, DockArea, DockPlacement, DropIndicator, DropPlaceholderBounds, NodeId,
    Panel as BasePanel, PanelId, PanelView, TabGroupContext,
};
use gpui_kit::base::Placement;
use crate::restore::DockSpot;
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::gpui::{
    div, point, prelude::FluentBuilder as _, px, AnyElement, App, Bounds, Context, Entity, Global,
    Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Render,
    SharedString, Size, Styled as _, Window,
};

use crate::edge_tabs::{chrome_button, panel_title, TabEdgeStyle, TITLE_BUTTON, TITLE_BUTTON_GAP};
use crate::engine::TabIndicator;
use crate::sidebar::{PanelResolver, RestoreReport, Sidebars};
use crate::typography::{scaled, TEXT_SIZE};

/// The drop overlay colours of the installed theme: Lace's `OVERLAY`
/// category. [`crate::skin`] installs it with every theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropOverlayStyle {
    /// The drop region's outline, and the lit target.
    pub frame: Hsla,
    /// The drop region's fill; translucent, so the panes under it show.
    pub fill: Hsla,
    /// A target's face.
    pub cell: Hsla,
    /// The area glyph drawn on each target.
    pub glyph: Hsla,
}

impl Default for DropOverlayStyle {
    fn default() -> Self {
        // Lace's fallbacks: a steel-blue frame over a quarter-opaque fill.
        let blue = gpui_kit::gpui::hsla(0.6, 0.6, 0.31, 1.);
        Self {
            frame: blue,
            fill: blue.opacity(0.25),
            cell: gpui_kit::gpui::hsla(0., 0., 0.16, 1.),
            glyph: gpui_kit::gpui::hsla(0., 0., 0.9, 1.),
        }
    }
}

impl Global for DropOverlayStyle {}

impl DropOverlayStyle {
    /// The style the running app installed, or the default.
    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    /// Install `style` for every dock in the app.
    pub fn install(style: Self, cx: &mut App) {
        cx.set_global(style);
    }
}

/// How opaque a pane in flight is: enough to read it, not so much that it
/// hides the drop targets under it.
pub const FLOAT_OPACITY: f32 = 0.88;

/// The size of a pane in flight whose docked size is unknown.
pub const FALLBACK_SIZE: Size<Pixels> = Size {
    width: px(360.),
    height: px(260.),
};

thread_local! {
    /// Where each tab group was last painted, so a drag can lift the pane
    /// out at the size it had in the dock. The dock's groups live on the UI
    /// thread, as does every reader.
    static GROUP_BOUNDS: RefCell<HashMap<u64, Bounds<Pixels>>> = RefCell::new(HashMap::new());
}

/// Note where `node`'s group was painted.
pub(crate) fn record_group(node: NodeId, bounds: Bounds<Pixels>) {
    GROUP_BOUNDS.with(|map| {
        map.borrow_mut().insert(node.as_u64(), bounds);
    });
}

/// The size `node`'s group was last painted at.
pub(crate) fn group_size(node: NodeId) -> Option<Size<Pixels>> {
    group_bounds(node).map(|bounds| bounds.size)
}

pub(crate) fn group_bounds(node: NodeId) -> Option<Bounds<Pixels>> {
    GROUP_BOUNDS.with(|map| map.borrow().get(&node.as_u64()).copied())
}

/// A pane in flight: the drag preview for a dock tab or a sidebar tab.
///
/// gpui places a drag preview so that the pointer keeps the offset it had
/// inside the element the drag started on. The preview's first tab stands
/// where that element was, so the pane hangs from the tab under the pointer.
pub struct FloatingPane {
    panel: Arc<dyn PanelView>,
    size: Size<Pixels>,
}

impl FloatingPane {
    pub fn new(panel: Arc<dyn PanelView>, size: Size<Pixels>) -> Self {
        Self { panel, size }
    }
}

impl Render for FloatingPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let edges = TabEdgeStyle::current(cx);
        let overlay = DropOverlayStyle::current(cx);
        let title = panel_title(&self.panel, window, cx);
        let theme = cx.theme();
        let strip_height = if edges.height > px(0.) { edges.height } else { px(32.) };
        let outline = edges.outline.max(px(0.));
        let bar = edges.indicator_width.max(px(1.));
        let radius = edges.frame_radius.max(px(0.));

        let tab = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            // The docked tab's padding without its close box.
            .pl(px(8.) - outline)
            .pr(px(9.) - outline)
            .h_full()
            .text_size(TEXT_SIZE)
            .whitespace_nowrap()
            .bg(theme.tab_active)
            .text_color(theme.tab_active_foreground)
            .when(edges.radius > px(0.), |this| this.rounded_t(edges.radius))
            .when(outline > px(0.), |this| {
                this.border_l(outline)
                    .border_t(outline)
                    .border_r(outline)
                    .border_color(edges.outline_active)
            })
            .when(edges.indicator == TabIndicator::Top, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(bar)
                        .bg(edges.indicator_color),
                )
            })
            .when(edges.indicator == TabIndicator::Bottom, |this| {
                this.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(bar)
                        .bg(edges.indicator_color),
                )
            })
            .child(title);

        div()
            .w(self.size.width)
            .h(self.size.height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .opacity(FLOAT_OPACITY)
            .bg(match edges.panel_bg {
                Some(color) => color.into(),
                None => theme.tokens.background.background,
            })
            .rounded(radius)
            .border_1()
            .border_color(overlay.frame)
            .map(|frame| {
                if crate::skin::modern_look(cx) {
                    let is_light = !cx.theme().mode.is_dark();
                    frame.shadow(crate::modern::box_shadows(crate::modern::Elevation::Overlay, is_light))
                } else {
                    frame.shadow_lg()
                }
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_end()
                    .h(strip_height)
                    .bg(theme.tab_bar)
                    .when(radius > px(0.), |this| this.rounded_t(radius))
                    .child(tab),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.panel.view()),
            )
    }
}

// ---------------------------------------------------------------------------
// Panes that stay out
// ---------------------------------------------------------------------------

/// The smallest a floating pane goes when a saved size is restored: a pane
/// too small to hold its title bar could not be brought back.
const MIN_FLOAT: Size<Pixels> = Size {
    width: px(160.),
    height: px(120.),
};

/// One panel afloat, as a saved layout names it.
///
/// Named by the host's key, never by a `PanelId`: the layout file outlives
/// the entity.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FloatingPaneState {
    pub key: String,
    /// The pane's top-left corner, in the coordinates of the container the
    /// layer is rendered in.
    pub position: Point<Pixels>,
    pub size: Size<Pixels>,
    /// Where the pane sat in the dock before it floated, so docking it puts
    /// it back there. `None` docks it into the centre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<DockSpot>,
}

impl FloatingPaneState {
    pub fn new(key: impl Into<String>, position: Point<Pixels>, size: Size<Pixels>) -> Self {
        Self {
            key: key.into(),
            position,
            size,
            home: None,
        }
    }
}

/// The panes that are out of the dock — the half of a layout
/// [`DockAreaState`](gpui_kit::base::dock::DockAreaState) cannot describe.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FloatingPanesState {
    /// Matches the dock state's version, so a host can version them together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<usize>,
    pub entries: Vec<FloatingPaneState>,
}

impl FloatingPanesState {
    pub fn new(entries: Vec<FloatingPaneState>) -> Self {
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
    pub fn get(&self, key: &str) -> Option<&FloatingPaneState> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    /// Split the saved entries into the ones the host can provide now and the
    /// ones it cannot, keeping their order in both.
    pub fn partition(
        &self,
        available: impl Fn(&str) -> bool,
    ) -> (Vec<FloatingPaneState>, Vec<FloatingPaneState>) {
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

/// One pane as [`FloatingLayer::save`] sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneEntry {
    pub key: String,
    pub position: Point<Pixels>,
    pub size: Size<Pixels>,
    pub home: Option<DockSpot>,
}

/// Assemble a [`FloatingPanesState`] from what the layer holds.
///
/// Pure, and separate from [`FloatingLayer::save`] for that reason: the
/// assembly is where entries get lost, so it is the part worth testing
/// without a window. Entries a restore could not provide are appended
/// unchanged, so the layout keeps waiting for them.
pub fn floating_panes_state(
    panes: &[PaneEntry],
    missing: &[FloatingPaneState],
) -> FloatingPanesState {
    let mut entries: Vec<FloatingPaneState> = panes
        .iter()
        .map(|pane| FloatingPaneState {
            key: pane.key.clone(),
            position: pane.position,
            size: pane.size,
            home: pane.home.clone(),
        })
        .collect();
    entries.extend(missing.iter().cloned());
    FloatingPanesState {
        version: None,
        entries,
    }
}

/// How a panel leaves the dock: `DockArea::remove_panel` needs the concrete
/// entity, so it is captured when the panel is offered to the layer.
type Remover = Rc<dyn Fn(&mut DockArea, &mut Window, &mut Context<DockArea>)>;

/// A panel the host allows to float.
struct Floatable {
    id: PanelId,
    remove: Remover,
}

/// A pane currently out of the dock.
struct Afloat {
    key: String,
    id: PanelId,
    view: Arc<dyn PanelView>,
    position: Point<Pixels>,
    size: Size<Pixels>,
    /// Where it sat in the dock, to dock back into.
    home: Option<DockSpot>,
}

/// The panes lifted out of the dock, drawn over it.
///
/// Render this inside the positioned container that holds the dock (the same
/// one [`crate::sidebar::Sidebars`] goes in): each pane is placed in that
/// container's coordinates, and the layer itself takes no room and no pointer
/// input of its own.
///
/// A pane is out of the dock, not a second copy of it: [`FloatingLayer::float`]
/// removes the panel from the [`DockArea`] first, and [`FloatingLayer::dock`]
/// puts it back.
pub struct FloatingLayer {
    area: Entity<DockArea>,
    sidebars: Option<Entity<Sidebars>>,
    /// The panels the host offers, by key.
    floatable: HashMap<String, Floatable>,
    /// The panes that are out, in the order they were lifted.
    panes: Vec<Afloat>,
    /// Saved entries whose panel this build does not have.
    missing: Vec<FloatingPaneState>,
}

impl FloatingLayer {
    /// A layer over `area`. Nothing floats until [`FloatingLayer::float`] or
    /// [`FloatingLayer::restore`] says so.
    pub fn new(area: Entity<DockArea>) -> Self {
        Self {
            area,
            sidebars: None,
            floatable: HashMap::new(),
            panes: Vec::new(),
            missing: Vec::new(),
        }
    }

    /// Include the full-width bands of the wrapper around this layer's dock.
    pub fn with_sidebars(mut self, sidebars: Entity<Sidebars>) -> Self {
        self.sidebars = Some(sidebars);
        self
    }

    /// Allow `panel` to float under `key`.
    pub fn floatable<P: BasePanel>(&mut self, panel: &Entity<P>, key: impl Into<String>) {
        let remove = crate::restore::remover(panel);
        self.floatable.insert(
            key.into(),
            Floatable {
                id: PanelId::from(panel.entity_id()),
                remove,
            },
        );
    }

    /// Offer the panels the dock holds now for floating, for after a
    /// `DockArea::load`, which hands back no handles.
    ///
    /// `choose` names each panel not yet offered, by `Panel::panel_name`,
    /// with its key, or `None` to leave it alone. Only panels whose builder
    /// called [`crate::restore::track`] can be offered. Returns how many were
    /// adopted.
    pub fn adopt(
        &mut self,
        cx: &App,
        mut choose: impl FnMut(&'static str, PanelId) -> Option<String>,
    ) -> usize {
        let mut adopted = 0;
        let docked = match &self.sidebars {
            Some(sidebars) => sidebars.read(cx).dock_areas()
                .flat_map(|(_, area)| crate::restore::dock_panels(area.read(cx)))
                .collect(),
            None => crate::restore::dock_panels(self.area.read(cx)),
        };
        // Forget the entities a load threw away, so a key names only the
        // panel that is here now.
        let panes = &self.panes;
        self.floatable.retain(|_, f| {
            docked.iter().any(|(id, _)| *id == f.id) || panes.iter().any(|p| p.id == f.id)
        });
        for (id, view) in docked {
            if self.floatable.values().any(|f| f.id == id) {
                continue;
            }
            let Some(remove) = crate::restore::tracked(id) else {
                continue;
            };
            let Some(key) = choose(view.panel_name(cx), id) else {
                continue;
            };
            self.floatable.insert(key, Floatable { id, remove });
            adopted += 1;
        }
        adopted
    }

    /// The panel `key` names, afloat or offered.
    pub fn panel(&self, key: &str) -> Option<PanelId> {
        self.panes
            .iter()
            .find(|pane| pane.key == key)
            .map(|pane| pane.id)
            .or_else(|| self.floatable.get(key).map(|f| f.id))
    }

    /// Whether `key` is afloat.
    pub fn is_floating(&self, key: &str) -> bool {
        self.panes.iter().any(|pane| pane.key == key)
    }

    /// The keys afloat, in the order they were lifted.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.panes.iter().map(|pane| pane.key.as_str())
    }

    /// Lift `key` out of the dock and place it at `position`, `size`.
    ///
    /// `false` when the host never offered that key through
    /// [`FloatingLayer::floatable`]. A pane already out only moves.
    pub fn float(
        &mut self,
        key: &str,
        position: Point<Pixels>,
        size: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(pane) = self.panes.iter_mut().find(|pane| pane.key == key) {
            pane.position = position;
            pane.size = size;
            cx.notify();
            return true;
        }
        let Some(floatable) = self.floatable.get(key) else {
            return false;
        };
        let (id, remove) = (floatable.id, floatable.remove.clone());
        // The view the dock holds for it, so the two never disagree about
        // which panel the key names.
        let location = self.sidebars.as_ref().and_then(|sidebars| sidebars.read(cx).panel_home(id, cx));
        let (source, home) = match location {
            Some((area, spot)) => (area, Some(spot)),
            None => (self.area.clone(), DockSpot::of(self.area.read(cx), id)),
        };
        let Some(view) = source.read(cx).panel(id).cloned() else {
            return false;
        };
        source.update(cx, |area, cx| remove(area, window, cx));
        self.place(key.to_owned(), id, view, position, size, home);
        cx.notify();
        true
    }

    /// Afloat a view the host owns, under `key`.
    ///
    /// For a pane a saved layout names but the dock does not hold: the pane
    /// was out when the layout was saved, so there is nothing to remove. A
    /// host that rebuilt the layout with `DockArea::load` has no handle for
    /// the panels the registry built, which is what this is for.
    pub fn float_view(
        &mut self,
        key: impl Into<String>,
        view: Arc<dyn PanelView>,
        position: Point<Pixels>,
        size: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = view.panel_id(cx);
        self.place(key.into(), id, view, position, size, None);
        cx.notify();
        true
    }

    /// Put a pane where the layout says it goes, or move the one that is
    /// already out.
    fn place(
        &mut self,
        key: String,
        id: PanelId,
        view: Arc<dyn PanelView>,
        position: Point<Pixels>,
        size: Size<Pixels>,
        home: Option<DockSpot>,
    ) {
        if let Some(pane) = self.panes.iter_mut().find(|pane| pane.key == key) {
            pane.position = position;
            pane.size = size;
            return;
        }
        self.panes.push(Afloat {
            key,
            id,
            view,
            position,
            size,
            home,
        });
    }

    /// Put a floating pane back into the dock where it floated from, or the
    /// group nearest that place when the layout has changed; into the centre
    /// when it has no saved place.
    pub fn dock(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.panes.iter().position(|pane| pane.key == key) else {
            return false;
        };
        let pane = self.panes.remove(ix);
        let band = pane.home.as_ref().and_then(|home| home.band);
        let area = match (&self.sidebars, band) {
            (Some(sidebars), Some(_)) => sidebars.update(cx, |sidebars, cx| {
                sidebars.home_area(band, window, cx)
            }),
            _ => self.area.clone(),
        };
        area.update(cx, |area, cx| {
            crate::restore::put_back(
                area,
                pane.view.clone(),
                None,
                pane.home.as_ref(),
                DockPlacement::Center,
                window,
                cx,
            );
        });
        cx.notify();
        true
    }

    /// The panes as a saved state, missing entries included so they survive
    /// another save.
    pub fn save(&self) -> FloatingPanesState {
        let panes: Vec<PaneEntry> = self
            .panes
            .iter()
            .map(|pane| PaneEntry {
                key: pane.key.clone(),
                position: pane.position,
                size: pane.size,
                home: pane.home.clone(),
            })
            .collect();
        floating_panes_state(&panes, &self.missing)
    }

    /// The entries a restore could not provide.
    pub fn missing(&self) -> &[FloatingPaneState] {
        &self.missing
    }

    /// Float the saved entries the host offers, and keep the rest as missing
    /// entries.
    ///
    /// A restored pane is taken out of the dock, so a layout that also
    /// restored it there does not show it twice. A pane already afloat only
    /// moves to its saved place.
    pub fn restore(
        &mut self,
        state: &FloatingPanesState,
        resolve: &mut PanelResolver<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RestoreReport {
        let mut report = RestoreReport::default();
        self.missing.clear();
        for entry in &state.entries {
            let size = Size {
                width: entry.size.width.max(MIN_FLOAT.width),
                height: entry.size.height.max(MIN_FLOAT.height),
            };
            let already = self.is_floating(&entry.key);
            // A panel the dock holds now comes out of it; one it does not is
            // a pane the host rebuilds, since a saved layout that also
            // restored the dock has no handle for it.
            let restored = self.float(&entry.key, entry.position, size, window, cx)
                || resolve(&entry.key, window, cx).is_some_and(|view| {
                    self.float_view(entry.key.clone(), view, entry.position, size, cx)
                });
            if restored
                && let Some(home) = &entry.home
                && let Some(pane) = self.panes.iter_mut().find(|pane| pane.key == entry.key)
            {
                pane.home = Some(home.clone());
            }
            if !restored {
                // Kept in place: a layout missing one pane is still the
                // layout, and the entry comes back when the panel does.
                self.missing.push(FloatingPaneState {
                    size,
                    ..entry.clone()
                });
                report.missing.push(entry.key.clone());
            } else if already {
                report.skipped.push(entry.key.clone());
            } else {
                report.restored.push(entry.key.clone());
            }
        }
        cx.notify();
        report
    }

    /// Drop a missing entry.
    pub fn forget_missing(&mut self, key: &str, cx: &mut Context<Self>) {
        self.missing.retain(|entry| entry.key != key);
        cx.notify();
    }

    /// Float the panel behind a missing entry, once the host offers it.
    pub fn replace_missing(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(ix) = self.missing.iter().position(|entry| entry.key == key) else {
            return false;
        };
        let entry = self.missing.remove(ix);
        self.float(&entry.key, entry.position, entry.size, window, cx)
    }

    /// A missing entry's card: the same frame as a floating pane, holding the
    /// placeholder and the key the layout is waiting for.
    fn missing_card(
        &self,
        entry: &FloatingPaneState,
        strip: Pixels,
        radius: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (bg, bar, border, text) = (
            theme.colors.background,
            theme.colors.tab_bar,
            theme.colors.drag_border,
            theme.colors.foreground,
        );
        let key = entry.key.clone();
        let title = div()
            .flex()
            .flex_none()
            .items_center()
            .h(strip)
            .pl(px(10.))
            .pr(px(6.))
            .gap(scaled(TITLE_BUTTON_GAP, cx))
            .bg(bar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(TEXT_SIZE)
                    .text_color(text)
                    .child(key.clone()),
            )
            .child(
                chrome_button(
                    "lace-floating-forget",
                    crate::dock_icons::DockIcon::Close,
                    scaled(TITLE_BUTTON, cx),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.forget_missing(&key.clone(), cx);
                })),
            );
        div()
            .id(SharedString::from(format!("lace-floating-missing:{}", entry.key)))
            .absolute()
            .left(entry.position.x)
            .top(entry.position.y)
            .w(entry.size.width)
            .h(entry.size.height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .occlude()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(border)
            .child(title)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(crate::placeholder::missing_panel_view(
                        entry.key.clone(),
                        "The saved layout keeps this pane ready for it.",
                        cx,
                    )),
            )
            .into_any_element()
    }
}

impl Render for FloatingLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let edges = TabEdgeStyle::current(cx);
        let radius = edges.frame_radius.max(px(0.));
        let strip = if edges.height > px(0.) {
            edges.height
        } else {
            px(32.)
        };
        let theme = cx.theme();
        let (bg, bar, border, text) = (
            theme.colors.background,
            theme.colors.tab_bar,
            theme.colors.drag_border,
            theme.colors.foreground,
        );

        let cards: Vec<AnyElement> = self
            .panes
            .iter()
            .map(|pane| {
                let key = pane.key.clone();
                let title = div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(strip)
                    .pl(px(10.))
                    .pr(px(6.))
                    .gap(scaled(TITLE_BUTTON_GAP, cx))
                    .bg(bar)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(TEXT_SIZE)
                            .text_color(text)
                            .child(key.clone()),
                    )
                    .child(
                        chrome_button(
                            "lace-floating-dock",
                            crate::dock_icons::DockIcon::Dock,
                            scaled(TITLE_BUTTON, cx),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.dock(&key.clone(), window, cx);
                        })),
                    );
                div()
                    .id(SharedString::from(format!("lace-floating:{}", pane.key)))
                    .absolute()
                    .left(pane.position.x)
                    .top(pane.position.y)
                    .w(pane.size.width)
                    .h(pane.size.height)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .occlude()
                    .rounded(radius)
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .shadow_lg()
                    .child(title)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .child(pane.view.view()),
                    )
                    .into_any_element()
            })
            .collect();
        let missing: Vec<AnyElement> = self
            .missing
            .iter()
            .map(|entry| self.missing_card(entry, strip, radius, cx))
            .collect();

        // No size of its own: the panes are placed in the coordinates of the
        // positioned container this layer is rendered in.
        div().children(cards).children(missing)
    }
}

/// One of the five drop targets on Lace's overlay cross.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Area {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

impl Area {
    const ALL: [Area; 5] = [Area::Left, Area::Right, Area::Top, Area::Bottom, Area::Center];

    fn of(placement: Option<Placement>) -> Self {
        match placement {
            Some(Placement::Left) => Area::Left,
            Some(Placement::Right) => Area::Right,
            Some(Placement::Top) => Area::Top,
            Some(Placement::Bottom) => Area::Bottom,
            None => Area::Center,
        }
    }

    fn placement(self) -> Option<Placement> {
        match self {
            Self::Left => Some(Placement::Left),
            Self::Right => Some(Placement::Right),
            Self::Top => Some(Placement::Top),
            Self::Bottom => Some(Placement::Bottom),
            Self::Center => None,
        }
    }

    /// The target's place on the cross, in cells from the centre one.
    fn grid(self) -> (f32, f32) {
        match self {
            Area::Left => (-1., 0.),
            Area::Right => (1., 0.),
            Area::Top => (0., -1.),
            Area::Bottom => (0., 1.),
            Area::Center => (0., 0.),
        }
    }
}

/// A target's side.
pub(crate) const CELL: Pixels = px(30.);
/// Between targets.
const CELL_GAP: Pixels = px(4.);
/// The glyph box inside a target.
const GLYPH: Pixels = px(18.);

/// Where a target sits within a region of `size`: the cross is centred.
fn cell_origin(size: Size<Pixels>, area: Area) -> Point<Pixels> {
    let (gx, gy) = area.grid();
    let step = CELL + CELL_GAP;
    point(
        size.width * 0.5 - CELL * 0.5 + step * gx,
        size.height * 0.5 - CELL * 0.5 + step * gy,
    )
}

/// Whether a region of `size` has room for the cross with a margin around it.
fn cross_fits(size: Size<Pixels>) -> bool {
    let span = CELL * 3. + CELL_GAP * 2. + px(16.);
    size.width >= span && size.height >= span
}

/// The glyph on a target: a box with the part a drop there would take
/// filled in.
fn glyph(area: Area, color: Hsla) -> impl IntoElement {
    let half = (GLYPH - px(2.)) * 0.5;
    let fill = div().absolute().bg(color);
    let fill = match area {
        Area::Left => fill.left_0().top_0().bottom_0().w(half),
        Area::Right => fill.right_0().top_0().bottom_0().w(half),
        Area::Top => fill.left_0().right_0().top_0().h(half),
        Area::Bottom => fill.left_0().right_0().bottom_0().h(half),
        Area::Center => fill.left(px(2.)).right(px(2.)).top(px(2.)).bottom(px(2.)),
    };
    div()
        .relative()
        .size(GLYPH)
        .border_1()
        .border_color(color)
        .rounded(px(2.))
        .child(fill)
}

/// How opaque the drop targets are: present, but quiet over the panes.
pub const CROSS_OPACITY: f32 = 0.75;

/// The target colours, taken from the theme's own surfaces rather than a
/// fixed dark face and white glyph: the face is the tab bar, the glyph the
/// muted text, the frame and the lit target the overlay frame.
#[derive(Clone, Copy)]
pub(crate) struct CrossColors {
    frame: Hsla,
    face: Hsla,
    glyph: Hsla,
    lit_glyph: Hsla,
}

pub(crate) fn cross_colors(style: &DropOverlayStyle, cx: &App) -> CrossColors {
    let theme = cx.theme();
    CrossColors {
        frame: style.frame,
        face: theme.colors.tab_bar,
        glyph: theme.colors.muted_foreground,
        lit_glyph: theme.colors.tab_bar,
    }
}

/// One drop target, absolutely placed by the caller.
pub(crate) fn cross_cell(area: Area, lit: bool, colors: CrossColors) -> gpui_kit::gpui::Div {
    div()
        .absolute()
        .size(CELL)
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(colors.frame)
        .bg(if lit { colors.frame } else { colors.face })
        .opacity(CROSS_OPACITY)
        .child(glyph(area, if lit { colors.lit_glyph } else { colors.glyph }))
}

/// Make the five drawn cells actual drop targets. Between the cells,
/// gpui-base still resolves drops in the group's larger content zones.
pub(crate) fn cross_drop_targets(group: &TabGroupContext) -> Vec<AnyElement> {
    let Some(indicator) = group.drop_indicator() else {
        return Vec::new();
    };
    let region = indicator.bounds().size;
    if !cross_fits(region) {
        return Vec::new();
    }
    Area::ALL.into_iter().map(|area| {
        let origin = cell_origin(region, area);
        let group = group.clone();
        div()
            .id(SharedString::from(format!("lace-group-drop:{area:?}")))
            .absolute()
            .left(origin.x)
            .top(origin.y)
            .size(CELL)
            .occlude()
            .on_drop(move |item: &AnyDrag, window, cx| {
                group.drop_item(item.clone(), area.placement(), window, cx);
            })
            .into_any_element()
    }).collect()
}

pub(crate) fn cross_drop_overlay(indicator: DropIndicator, window: &Window, cx: &App) -> AnyElement {
    let bounds = indicator.bounds();
    let pointer = window.mouse_position() - bounds.origin;
    let area = cross_fits(bounds.size).then(|| Area::ALL.into_iter().find(|&area| {
        Bounds { origin: cell_origin(bounds.size, area), size: Size::new(CELL, CELL) }.contains(&pointer)
    })).flatten();
    paint_drop_overlay(indicator, area, cx)
}

/// Lace's drop overlay for a hovered group: where the drop would land,
/// filled translucent inside a frame, and the target cross with the hovered
/// target lit. Positioned in the group's content region, which the dock
/// lays it over; it takes no pointer input, so the drop still reaches the
/// group under it.
pub fn drop_overlay(indicator: DropIndicator, cx: &App) -> AnyElement {
    paint_drop_overlay(indicator, None, cx)
}

fn paint_drop_overlay(indicator: DropIndicator, area: Option<Area>, cx: &App) -> AnyElement {
    let style = DropOverlayStyle::current(cx);
    let region = indicator.bounds().size;
    let to = area.map_or(indicator.to(), |area| {
        DropPlaceholderBounds::for_placement(indicator.bounds(), area.placement())
    });
    let hovered = area.unwrap_or_else(|| Area::of(indicator.placement()));

    let target = div()
        .absolute()
        .left(to.origin().x)
        .top(to.origin().y)
        .w(to.size().width)
        .h(to.size().height)
        .bg(style.fill)
        .border_1()
        .border_color(style.frame)
        .rounded(px(3.));

    let colors = cross_colors(&style, cx);
    let cells = cross_fits(region).then(|| {
        Area::ALL.into_iter().map(move |area| {
            let origin = cell_origin(region, area);
            cross_cell(area, area == hovered, colors)
                .left(origin.x)
                .top(origin.y)
        })
    });

    div()
        .absolute()
        .left_0()
        .top_0()
        .w(region.width)
        .h(region.height)
        .child(target)
        .children(cells.into_iter().flatten())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::gpui::size;

    #[test]
    fn a_floating_state_survives_json() {
        let state = FloatingPanesState {
            version: Some(2),
            entries: vec![FloatingPaneState::new("notes", point(px(40.), px(80.)), size(px(360.), px(260.)))],
        };
        let json = serde_json::to_string(&state).unwrap();
        assert_eq!(serde_json::from_str::<FloatingPanesState>(&json).unwrap(), state);
        // A hand-written file, with nothing but what it needs.
        let hand = r#"{"entries":[{"key":"notes","position":{"x":10,"y":20},"size":{"width":300,"height":200}}]}"#;
        assert_eq!(
            serde_json::from_str::<FloatingPanesState>(hand).unwrap(),
            FloatingPanesState::new(vec![FloatingPaneState::new(
                "notes",
                point(px(10.), px(20.)),
                size(px(300.), px(200.))
            )])
        );
    }

    #[test]
    fn save_writes_panes_by_key_and_keeps_missing_entries() {
        let panes = [PaneEntry {
            key: "console".into(),
            position: point(px(120.), px(90.)),
            size: size(px(420.), px(300.)),
            home: None,
        }];
        let missing = [FloatingPaneState::new(
            "ext.terminal",
            point(px(10.), px(10.)),
            size(px(200.), px(150.)),
        )];
        let state = floating_panes_state(&panes, &missing);
        assert_eq!(state.len(), 2);
        assert_eq!(state.entries[0].key, "console");
        assert_eq!(state.get("ext.terminal"), Some(&missing[0]));
    }

    #[test]
    fn a_restore_with_a_missing_pane_keeps_its_entry_through_save() {
        let saved = FloatingPanesState::new(vec![
            FloatingPaneState::new("console", point(px(120.), px(90.)), size(px(420.), px(300.))),
            FloatingPaneState::new("ext.terminal", point(px(10.), px(10.)), size(px(200.), px(150.))),
        ]);
        // What FloatingLayer::restore does with a key the host never offered:
        // float what it can, keep the rest.
        let (provided, missing) = saved.partition(|key| key != "ext.terminal");
        assert_eq!(provided.len(), 1);
        assert_eq!(missing.len(), 1);
        let panes: Vec<PaneEntry> = provided
            .iter()
            .map(|entry| PaneEntry {
                key: entry.key.clone(),
                position: entry.position,
                size: entry.size,
                home: entry.home.clone(),
            })
            .collect();
        let saved_again = floating_panes_state(&panes, &missing);
        assert_eq!(saved_again, saved);
        assert!(serde_json::to_string(&saved_again).unwrap().contains("ext.terminal"));
    }

    #[test]
    fn the_cross_centres_on_the_region() {
        let region = size(px(400.), px(300.));
        let centre = cell_origin(region, Area::Center);
        assert_eq!(centre, point(px(185.), px(135.)));
        // Neighbours sit one cell and one gap away.
        assert_eq!(cell_origin(region, Area::Left), point(px(151.), px(135.)));
        assert_eq!(cell_origin(region, Area::Bottom), point(px(185.), px(169.)));
    }

    #[test]
    fn a_small_region_drops_the_cross_but_keeps_the_target() {
        assert!(cross_fits(size(px(200.), px(200.))));
        assert!(!cross_fits(size(px(90.), px(400.))));
    }

    #[test]
    fn placements_map_to_their_target() {
        assert_eq!(Area::of(None), Area::Center);
        assert_eq!(Area::of(Some(Placement::Left)), Area::Left);
        assert_eq!(Area::of(Some(Placement::Bottom)), Area::Bottom);
    }
}

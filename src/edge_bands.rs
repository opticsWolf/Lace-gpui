//! Full-width, centre-only docks owned by the sidebar wrapper.

use std::rc::Rc;

use gpui_kit::base::dock::{DockArea, DockAreaState, DockPlacement};
use gpui_kit::base::resize_handle;
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::gpui::{
    div, px, App, AppContext as _, Axis, Context, Empty, Entity, InteractiveElement as _,
    ParentElement as _, Pixels, SharedString, Styled as _, Subscription,
};

use crate::geometry::GeometryDockSkin;
use crate::sidebar::Sidebars;

/// A full-width edge of the dock wrapped by [`Sidebars`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandEdge {
    Top,
    Bottom,
}

impl BandEdge {
    pub(crate) const ALL: [Self; 2] = [Self::Top, Self::Bottom];

    pub(crate) fn index(self) -> usize {
        match self {
            Self::Top => 0,
            Self::Bottom => 1,
        }
    }
}

/// The panes and preferred height of one full-width band.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DockBandState {
    pub dock: DockAreaState,
    pub height: Pixels,
}

/// Saved full-width bands. Missing entries collapse, including in older layouts.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DockBandsState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<DockBandState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<DockBandState>,
}

pub(crate) const BAND_HEIGHT: Pixels = px(200.);
const MIN_BAND: Pixels = px(80.);
const MIN_CENTER: Pixels = px(100.);

pub(crate) struct EdgeBand {
    pub area: Entity<DockArea>,
    pub height: Pixels,
    pub skin: Rc<GeometryDockSkin>,
    pub _events: Subscription,
}

impl EdgeBand {
    pub fn save(&self, cx: &App) -> Option<DockBandState> {
        let area = self.area.read(cx);
        area.layout(DockPlacement::Center)?
            .panels()
            .next()
            .map(|_| DockBandState {
                dock: area.dump(cx),
                height: self.height,
            })
    }

    pub fn visible(&self, cx: &App) -> bool {
        !self.area.read(cx).is_empty(DockPlacement::Center, cx)
    }
}

/// Leave a usable main row even if a tall saved layout opens in a short
/// window. Shrink two bands in proportion to their room above the minimum.
pub(crate) fn band_heights(heights: [Option<Pixels>; 2], space: Pixels) -> [Pixels; 2] {
    let available = (space - MIN_CENTER).max(px(0.));
    let count = heights.iter().flatten().count() as f32;
    let minimum = MIN_BAND.min(available / count.max(1.));
    let heights = heights.map(|height| height.map_or(px(0.), |height| height.max(minimum)));
    let total = heights[0] + heights[1];
    if total <= available {
        return heights;
    }
    let extra = (available - minimum * count).max(px(0.));
    let scale = f32::from(extra) / f32::from(total - minimum * count);
    heights.map(|height| {
        if height > px(0.) { minimum + (height - minimum) * scale } else { px(0.) }
    })
}

/// Clamp the dragged band against the *other* band's current visible height,
/// so resizing one splitter never has to move the other one.
pub(crate) fn resize_height(wanted: Pixels, space: Pixels, other: Pixels) -> Pixels {
    let max = (space - MIN_CENTER - other).max(px(0.));
    wanted.max(MIN_BAND).min(max)
}

pub(crate) fn seam(
    edge: BandEdge,
    skin: &Rc<GeometryDockSkin>,
    height: Pixels,
    left: Pixels,
    right: Pixels,
    cx: &mut Context<Sidebars>,
) -> impl gpui_kit::gpui::IntoElement {
    let skin = skin.clone();
    let style = skin.style();
    let background = style.gap.background.map_or(cx.theme().tokens.background.background, Into::into);
    let handle = resize_handle(
        SharedString::from(format!("lace-band-handle:{edge:?}")),
        Axis::Vertical,
    )
    .with_appearance(Rc::new(move |handle, window, cx| {
        gpui_kit::base::dock::DockAreaRenderer::render_split_handle(&*skin, handle, window, cx)
    }))
    .on_drag(edge, |_, _, _, cx| cx.new(|_| Empty))
    .on_drag_move(cx.listener(move |this, drag: &gpui_kit::gpui::DragMoveEvent<BandEdge>, _, cx| {
        if *drag.drag(cx) == edge {
            this.resize_band(edge, drag.event.position.y, cx);
        }
    }));

    // The line straddles the middle of the pane gap. The hit area is wider
    // than the line, so it remains usable when the configured gap is zero.
    div()
        .relative()
        .flex_none()
        .w_full()
        .h(height)
        .bg(background)
        .child(
            div()
                .absolute()
                .left(left)
                .right(right)
                .top(height * 0.5)
                .h_0()
                .child(handle),
        )
}

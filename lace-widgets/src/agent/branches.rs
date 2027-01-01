//! Branch lines for [`TranscriptView`](super::TranscriptView).
//!
//! The row model here is plain data: given the branches and the transcript,
//! it says which piece of each lane a virtualised row draws. The window code
//! lives beside it below, so scrolling never needs a second, full-height
//! drawing pass.

use std::rc::Rc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::gpui::{
    AnyElement, App, Bounds, ElementId, Hsla, InteractiveElement, IntoElement, LineCap, LineJoin,
    ParentElement, PathBuilder, PathStyle, SharedString, StatefulInteractiveElement, Styled,
    StrokeOptions, Window, canvas, div, point, px,
};

use super::transcript::{EntryId, TranscriptModel};
use crate::glyph;
use crate::style::tones::{self, Tone};
use crate::style::{hsla, paint, LaceStyle, State};

/// A branch of the conversation, for the lines on the left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchLine {
    /// What the host calls it.
    pub id: SharedString,
    /// For the tooltip: how the branch begins.
    pub label: SharedString,
    /// The branch this view shows.
    pub current: bool,
    /// The last entry it has in common with the shown branch. `None` for the
    /// shown one, and when that entry is older than what is loaded.
    pub shared: Option<EntryId>,
}

/// At most this many lines fit in the gutter.
pub(super) const MAX_LANES: usize = 6;
/// Width of one line's lane and clickable strip, px.
pub(super) const LANE_WIDTH: f32 = 12.0;

/// The part of one branch line a row contains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LanePiece {
    /// This branch has not started yet.
    None,
    /// A vertical line through the whole row.
    Line,
    /// The curve leaving the shown line at this row's lower edge.
    Fork,
}

/// One lane in one row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LaneRow {
    /// The branch this lane belongs to.
    pub branch: BranchLine,
    /// Whether this is the shown branch (always the first lane).
    pub current: bool,
    /// The branch's place among the other branches, for its colour.
    pub tone: usize,
    /// The line piece this row draws.
    pub piece: LanePiece,
}

/// The branch lines one virtualised row draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BranchRow {
    /// The visible lanes, shown branch first.
    pub lanes: Vec<LaneRow>,
    /// Branches beyond [`MAX_LANES`], counted in the last lane's tooltip.
    pub hidden: usize,
    /// Whether a fork leaves the shown line at this row's lower edge.
    pub dot: bool,
}

impl BranchRow {
    /// The label a lane shows on hover, including branches that did not fit.
    pub fn tooltip(&self, ix: usize) -> SharedString {
        let Some(lane) = self.lanes.get(ix) else {
            return SharedString::default();
        };
        if self.hidden > 0 && ix == self.lanes.len() - 1 {
            SharedString::from(format!(
                "{} · and {} more",
                lane.branch.label,
                self.hidden
            ))
        } else {
            lane.branch.label.clone()
        }
    }
}

/// The branch pieces at entry `ix`. Fewer than two branches need no gutter.
pub(super) fn row(
    branches: &[BranchLine],
    model: &TranscriptModel,
    ix: usize,
) -> Option<BranchRow> {
    if branches.len() < 2 {
        return None;
    }
    model.get(ix)?;
    // A host marks one branch current. If the marks are bad, the first mark
    // wins rather than making the row model panic or draw two shown lines.
    let current_ix = branches.iter().position(|b| b.current)?;
    let order = std::iter::once(current_ix)
        .chain((0..branches.len()).filter(|&i| i != current_ix));
    let lanes: Vec<LaneRow> = order
        .take(MAX_LANES)
        .map(|i| {
            let branch = &branches[i];
            let current = i == current_ix;
            let shared = if current {
                None
            } else {
                branch.shared.and_then(|id| model.index_of(id))
            };
            let piece = if current {
                LanePiece::Line
            } else {
                match shared {
                    Some(start) if ix < start => LanePiece::None,
                    Some(start) if ix == start => LanePiece::Fork,
                    _ => LanePiece::Line,
                }
            };
            LaneRow {
                branch: branch.clone(),
                current,
                tone: i.saturating_sub(if i > current_ix { 1 } else { 0 }),
                piece,
            }
        })
        .collect();
    let hidden = branches.len().saturating_sub(lanes.len());
    let dot = lanes
        .iter()
        .any(|lane| !lane.current && lane.piece == LanePiece::Fork);
    Some(BranchRow { lanes, hidden, dot })
}

/// Other branches take these tones in their order in the host's list. The
/// shown branch always uses the accent instead.
const BRANCH_TONES: [Tone; 5] = [
    Tone::Info,
    Tone::Success,
    Tone::Warning,
    Tone::Danger,
    Tone::Neutral,
];
/// Height of the curve that leaves the shown line, px.
const FORK_HEIGHT: f32 = 8.0;
/// Radius of the dot at a fork, px.
const DOT_RADIUS: f32 = 3.0;

/// Hover and click hooks the view supplies for its branch gutter.
pub(super) type HoverHook = Rc<dyn Fn(usize, bool, &mut App)>;
/// A non-current branch was clicked.
pub(super) type ClickHook = Rc<dyn Fn(SharedString, &mut App)>;

/// One row's branch gutter. Every row paints only its own piece, so the
/// virtualised list needs no full-height overlay.
pub(super) fn gutter(
    entry: EntryId,
    row: BranchRow,
    hovered: Option<usize>,
    style: &LaceStyle,
    on_hover: HoverHook,
    on_click: ClickHook,
) -> AnyElement {
    let p = &style.active;
    let colors: Vec<Hsla> = row
        .lanes
        .iter()
        .map(|lane| {
            if lane.current {
                hsla(p.accent)
            } else {
                let tone = BRANCH_TONES[lane.tone % BRANCH_TONES.len()];
                hsla(paint::ensure(
                    tones::tone_color(style, State::NORMAL, tone),
                    p.window,
                    3.0,
                ))
            }
        })
        .collect();
    let pieces: Vec<LanePiece> = row.lanes.iter().map(|lane| lane.piece).collect();
    let paint = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            paint_row(bounds, &pieces, &colors, hovered, row.dot, window);
        },
    )
    .absolute()
    .size_full();
    let strips = row.lanes.iter().enumerate().map(|(ix, lane)| {
        if lane.piece == LanePiece::None {
            return div().w(px(LANE_WIDTH)).h_full().flex_none().into_any_element();
        }
        let selector = format!("transcript-branch-{}-{ix}", entry.0);
        let label = row.tooltip(ix);
        let tip = label.clone();
        let hover = on_hover.clone();
        let click = on_click.clone();
        let id = lane.branch.id.clone();
        let current = lane.current;
        div()
            .id(ElementId::from(SharedString::from(selector.clone())))
            .debug_selector(move || selector.clone())
            .role(gpui_kit::gpui::Role::Button)
            .aria_label(label)
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .w(px(LANE_WIDTH))
            .h_full()
            .flex_none()
            .cursor_pointer()
            .on_hover(move |over, _, cx| hover(ix, *over, cx))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if !current {
                    click(id.clone(), cx);
                }
            })
            .into_any_element()
    });
    div()
        .relative()
        .w(px(row.lanes.len() as f32 * LANE_WIDTH))
        .flex_none()
        .self_stretch()
        .flex()
        .flex_col()
        .child(paint)
        .child(div().flex().flex_1().w_full().children(strips))
        .into_any_element()
}

/// Paint the pieces one row owns. Vertical strokes meet at the row edges;
/// a fork ends at the lower edge, where the next row's vertical line starts.
fn paint_row(
    bounds: Bounds<gpui_kit::gpui::Pixels>,
    pieces: &[LanePiece],
    colors: &[Hsla],
    hovered: Option<usize>,
    dot: bool,
    window: &mut Window,
) {
    let x0 = f32::from(bounds.origin.x);
    let y0 = f32::from(bounds.origin.y);
    let y1 = y0 + f32::from(bounds.size.height);
    let x = |lane: usize| x0 + (lane as f32 + 0.5) * LANE_WIDTH;
    for (ix, piece) in pieces.iter().copied().enumerate() {
        let width = if hovered == Some(ix) { 3.0 } else { 2.0 };
        let color = colors[ix];
        match piece {
            LanePiece::None => {}
            LanePiece::Line => {
                glyph::paint_polyline(window, &[(x(ix), y0), (x(ix), y1)], width, color);
            }
            LanePiece::Fork => {
                let start = (y1 - FORK_HEIGHT).max(y0);
                let mut path = PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(
                    StrokeOptions {
                        line_width: width,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..StrokeOptions::default()
                    },
                ));
                path.move_to(point(px(x(0)), px(start)));
                path.cubic_bezier_to(
                    point(px(x(ix)), px(y1)),
                    point(px(x(0)), px(y1)),
                    point(px(x(ix)), px(start)),
                );
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        }
    }
    if dot && !pieces.is_empty() {
        let y = (y1 - FORK_HEIGHT).max(y0);
        let pts: Vec<(f32, f32)> = (0..16)
            .map(|i| {
                let a = i as f32 * std::f32::consts::TAU / 16.0;
                (x(0) + DOT_RADIUS * a.cos(), y + DOT_RADIUS * a.sin())
            })
            .collect();
        glyph::paint_polygon(window, &pts, colors[0]);
    }
}

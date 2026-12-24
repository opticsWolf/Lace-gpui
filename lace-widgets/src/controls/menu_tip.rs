//! A menu item's tooltip.
//!
//! GPUI shows it (on hover, after its usual delay) and it looks like every
//! other [`tooltip`](super::container::tooltip), but it is not placed at the
//! pointer, where it would cover the item it describes: it sits beside the
//! item's menu, level with the item.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::gpui::{
    point, px, AnyElement, App, Bounds, Context, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, Pixels, Render, SharedString, Styled, Window,
};

use super::container::{tooltip, MENU_INSET};
use crate::style::{ActiveStyle, State};

/// The widest a menu tooltip grows before its text wraps, px.
const MAX_WIDTH: f32 = 320.0;
/// Between the menu (or, above and below, the item) and the tooltip, px.
const GAP: f32 = 2.0;
/// Room left between the tooltip and the window's edges, px.
const MARGIN: f32 = 4.0;

/// What a showing tooltip reads of its item, renewed each frame.
#[derive(Default)]
pub(super) struct Anchor {
    /// The item's text now: a row can be given another item while the
    /// tooltip is up.
    pub text: SharedString,
    /// Where the item was last laid out.
    pub row: Bounds<Pixels>,
    /// The item opens a submenu, which takes the room beside the menu.
    pub submenu: bool,
}

/// The tooltip of the item at an [`Anchor`].
pub(super) struct MenuTip(pub Rc<RefCell<Anchor>>);

impl Render for MenuTip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let max = MAX_WIDTH.min(f32::from(window.viewport_size().width) - 2.0 * MARGIN);
        let text = self.0.borrow().text.clone();
        let tip = tooltip(&style, State::NORMAL, text.clone())
            .max_w(px(max))
            .debug_selector(move || format!("menu-tip:{text}"));
        Beside { anchor: self.0.clone(), child: tip.into_any_element() }
    }
}

/// Moves its child from where GPUI laid the tooltip (the pointer) to the
/// item's side.
struct Beside {
    anchor: Rc<RefCell<Anchor>>,
    child: AnyElement,
}

impl Element for Beside {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (row, submenu) = {
            let a = self.anchor.borrow();
            (a.row, a.submenu)
        };
        let at = tip_origin(
            (f32::from(row.origin.x), f32::from(row.origin.y)),
            (f32::from(row.size.width), f32::from(row.size.height)),
            (f32::from(bounds.size.width), f32::from(bounds.size.height)),
            (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height)),
            submenu,
        );
        let offset = point(px(at.0) - bounds.origin.x, px(at.1) - bounds.origin.y);
        window.with_element_offset(point(offset.x.round(), offset.y.round()), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// Where a tooltip of `size` goes for an item at `row` (its top-left) of
/// `row_size`, in a window of `window` size.
///
/// Right of the item's menu, or left of it; level with the item. Below the
/// item (or above) where neither side has room, and for an item with a
/// submenu, which opens beside the menu.
fn tip_origin(
    row: (f32, f32),
    row_size: (f32, f32),
    size: (f32, f32),
    window: (f32, f32),
    submenu: bool,
) -> (f32, f32) {
    // From the item to the outside of its panel: the inset and the border.
    let edge = MENU_INSET + 1.0 + GAP;
    let right = row.0 + row_size.0 + edge;
    let left = row.0 - edge - size.0;
    let level = row.1.min(window.1 - MARGIN - size.1).max(MARGIN);
    if !submenu && right + size.0 <= window.0 - MARGIN {
        return (right, level);
    }
    if !submenu && left >= MARGIN {
        return (left, level);
    }
    let x = row.0.min(window.0 - MARGIN - size.0).max(MARGIN);
    let below = row.1 + row_size.1 + GAP;
    let y = if below + size.1 <= window.1 - MARGIN { below } else { (row.1 - GAP - size.1).max(MARGIN) };
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: (f32, f32) = (150.0, 20.0);
    const WINDOW: (f32, f32) = (800.0, 600.0);

    #[test]
    fn a_tooltip_sits_beside_the_menu_level_with_its_item() {
        assert_eq!(tip_origin((100.0, 50.0), ROW, (200.0, 40.0), WINDOW, false), (256.0, 50.0));
        // No room on the right: left of the menu.
        assert_eq!(tip_origin((600.0, 50.0), ROW, (200.0, 40.0), WINDOW, false), (394.0, 50.0));
        // Near the bottom: moved up.
        assert_eq!(tip_origin((100.0, 580.0), ROW, (200.0, 40.0), WINDOW, false), (256.0, 556.0));
    }

    #[test]
    fn without_room_beside_or_with_a_submenu_it_goes_below_or_above() {
        // Neither side, in a narrow window.
        assert_eq!(tip_origin((10.0, 50.0), ROW, (200.0, 40.0), (220.0, 600.0), false), (10.0, 72.0));
        // A submenu opens beside the menu.
        assert_eq!(tip_origin((100.0, 50.0), ROW, (200.0, 40.0), WINDOW, true), (100.0, 72.0));
        // At the bottom: above the item; at the right edge: kept inside.
        assert_eq!(tip_origin((700.0, 570.0), ROW, (200.0, 40.0), WINDOW, true), (596.0, 528.0));
    }
}

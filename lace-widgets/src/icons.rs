//! Named icons for the widgets: Lace's icon provider
//! ([`lace_gpui::icons`]) plus a builder the widgets take.
//!
//! An app registers its sets once; a button or menu item then asks for an
//! icon by name:
//!
//! ```ignore
//! lace_widgets::icons::register(IconSet::from_static("app", APP_ICONS), cx);
//! MenuItem::new("undo", "Undo").icon_rc(lace_widgets::icons::named("undo", cx));
//! ```

use std::rc::Rc;

use gpui_kit::gpui::{rems, svg as svg_element, App, IntoElement as _, Styled as _};

pub use lace_gpui::icons::*;

use crate::controls::Icon;

/// The size widgets draw an icon at, px (Qt's 16 px small icon) at font
/// scale 1.
pub const SIZE: f32 = 16.0;

/// The registered icon `name` (see [`Icons::lookup`]) as a widget icon,
/// drawn [`SIZE`] px in the colour the widget hands it.
pub fn named(name: &str, cx: &App) -> Option<Icon> {
    lookup(name, cx).map(|svg| icon(svg, SIZE))
}

/// `svg` as a widget icon, `size` px at font scale 1. It grows with the text
/// beside it, as the central font scale and [`with_font_scale`] set it.
///
/// [`with_font_scale`]: crate::with_font_scale
pub fn icon(svg: Svg, size: f32) -> Icon {
    let side = rems(size / 16.0);
    Rc::new(move |color| {
        svg_element().data(&svg).flex_none().size(side).text_color(color).into_any_element()
    })
}

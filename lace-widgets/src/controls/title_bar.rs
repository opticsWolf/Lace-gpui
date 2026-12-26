//! A window's own title bar, in the theme's colours in place of the
//! system's: an icon, the title in the middle, room for the app's own
//! controls, and the window buttons.
//!
//! The system still does what a title bar does: dragging, double-click to
//! maximise, the edge that resizes, Windows' snap layouts over the maximise
//! button, and macOS' own traffic lights.
//!
//! ```ignore
//! let options = WindowOptions { window_bounds, ..TitleBar::window_options() };
//! // and as the first thing in the window's column:
//! TitleBar::new("graph.json").icon(logo).modified(true)
//! ```

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, TitleBar as KitTitleBar};
use gpui_kit::gpui::{
    div, prelude::FluentBuilder, px, rgb, transparent_black, white, AnyElement, App, Global, Hsla, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, Role, SharedString, StatefulInteractiveElement, Styled, Window, WindowControlArea, WindowId,
    WindowOptions,
};

use super::button::Handler;
use crate::glyph;
use crate::style::{hsla, paint, ActiveStyle, State};

/// The title bar's height, px. It does not grow with the font size.
pub const TITLE_BAR_HEIGHT: f32 = 34.0;
/// Width of one of Windows' window buttons, px.
const CAPTION_BUTTON: f32 = 46.0;
/// Side of the glyph on it, px.
const CAPTION_GLYPH: f32 = 10.0;
/// The room the middled title leaves at either end, px, for the icon and the
/// window buttons.
const TITLE_INSET: f32 = 3.0 * CAPTION_BUTTON + 12.0;

/// The windows that draw a [`TitleBar`]: a dialog leaves it free.
#[derive(Default)]
struct TitleBars(HashSet<WindowId>);

impl Global for TitleBars {}

/// The height of `window`'s own title bar, px: 0 for one the system draws.
pub fn title_bar_height(window: &Window, cx: &App) -> f32 {
    let id = window.window_handle().window_id();
    let own = cx.try_global::<TitleBars>().is_some_and(|bars| bars.0.contains(&id));
    if own { TITLE_BAR_HEIGHT } else { 0.0 }
}

/// A window's title bar (see the module docs).
#[derive(IntoElement)]
pub struct TitleBar {
    title: SharedString,
    modified: bool,
    icon: Option<AnyElement>,
    start: Vec<AnyElement>,
    end: Vec<AnyElement>,
    on_close: Option<Handler>,
}

impl TitleBar {
    /// A title bar reading `title`.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), modified: false, icon: None, start: Vec::new(), end: Vec::new(), on_close: None }
    }

    /// The options of a window that draws its own title bar: the base of its
    /// [`WindowOptions`].
    pub fn window_options() -> WindowOptions {
        KitTitleBar::window_options()
    }

    /// Mark the title with a dot: there are unsaved changes.
    pub fn modified(mut self, on: bool) -> Self {
        self.modified = on;
        self
    }

    /// The app's icon, at the start.
    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }

    /// A control after the icon.
    pub fn start(mut self, el: impl IntoElement) -> Self {
        self.start.push(el.into_any_element());
        self
    }

    /// A control before the window buttons.
    pub fn end(mut self, el: impl IntoElement) -> Self {
        self.end.push(el.into_any_element());
        self
    }

    /// What the close button does on Linux, where the app closes the window
    /// itself (default: `remove_window`). Elsewhere the system asks
    /// `on_window_should_close`.
    pub fn on_close(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for TitleBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = window.window_handle().window_id();
        if title_bar_height(window, cx) == 0.0 {
            cx.default_global::<TitleBars>().0.insert(id);
        }
        let style = cx.lace().clone();
        let ink = if window.is_window_active() {
            hsla(style.active.window_text)
        } else {
            hsla(paint::muted(&style, State::NORMAL))
        };
        let title = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(TITLE_INSET))
            .right(px(TITLE_INSET))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .when(self.modified, |d| {
                d.child(
                    div()
                        .flex_none()
                        .size(px(7.))
                        .rounded_full()
                        .bg(hsla(style.active.accent))
                        .debug_selector(|| "title-bar:modified".into()),
                )
            })
            .child(div().min_w_0().truncate().child(self.title));
        let row = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .children(self.icon.map(|icon| div().flex_none().child(icon)))
            .children(self.start.into_iter().map(control))
            .child(div().flex_1())
            .children(self.end.into_iter().map(control));
        let bar = KitTitleBar::new()
            .relative()
            // The window's own ground, as between the dock's panels: the
            // lighter strips are the panels' and the dialogs'.
            .bg(cx.theme().background)
            .border_color(transparent_black())
            .child(row);
        let bar = match self.on_close {
            Some(f) => bar.on_close_window(move |_, window, cx| f(window, cx)),
            None => bar,
        };
        div()
            .relative()
            .flex_none()
            .w_full()
            .text_color(ink)
            .text_size(px(style.font_size))
            .debug_selector(|| "title-bar".into())
            .child(if cfg!(target_os = "windows") {
                bar.window_controls(false).child(caption_buttons(window, ink))
            } else {
                bar
            })
            // Over the bar, and no part of it to the pointer: it drags there.
            .child(title)
    }
}

/// A control in the bar: a press on it is the control's, and drags nothing.
fn control(el: AnyElement) -> impl IntoElement {
    div().flex_none().occlude().child(el)
}

/// Windows' minimise, maximise (or restore) and close buttons. The system
/// presses them, by where they are ([`WindowControlArea`]).
fn caption_buttons(window: &Window, ink: Hsla) -> impl IntoElement {
    let maximized = window.is_maximized();
    let button = |id: &'static str, label: &'static str, area: WindowControlArea| {
        let close = matches!(area, WindowControlArea::Close);
        let over = if close { rgb(0xc42b1c).into() } else { ink.opacity(0.1) };
        let down = if close { rgb(0xb3271a).into() } else { ink.opacity(0.18) };
        let on = if close { white() } else { ink };
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(label)
            .w(px(CAPTION_BUTTON))
            .h_full()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .text_color(ink)
            .hover(move |s| s.bg(over).text_color(on))
            .active(move |s| s.bg(down).text_color(on))
            // Covers the bar: that is a place to drag, and would win.
            .occlude()
            .window_control_area(area)
    };
    let mark = |shape: Caption| {
        glyph::glyph_box(CAPTION_GLYPH, CAPTION_GLYPH, move |b, window, _| {
            // The button's, which the pointer over it changes.
            let ink = window.text_style().color;
            let (x, y) = (f32::from(b.origin.x).round(), f32::from(b.origin.y).round());
            shape.paint(window, x, y, ink);
        })
    };
    let max = if maximized { ("Restore", Caption::Restore) } else { ("Maximize", Caption::Maximize) };
    div()
        .flex()
        .flex_none()
        .h_full()
        .child(button("caption:minimize", "Minimize", WindowControlArea::Min).child(mark(Caption::Minimize)))
        .child(button("caption:maximize", max.0, WindowControlArea::Max).child(mark(max.1)))
        .child(button("caption:close", "Close", WindowControlArea::Close).child(mark(Caption::Close)))
}

/// The glyph on a window button, thin lines as Windows draws them.
#[derive(Clone, Copy)]
enum Caption {
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl Caption {
    fn paint(self, window: &mut Window, x: f32, y: f32, ink: Hsla) {
        const PEN: f32 = 1.0;
        let s = CAPTION_GLYPH;
        // Half a pixel in: a 1 px line then covers whole pixels.
        let mut lines = |pts: &[(f32, f32)]| {
            for pair in pts.windows(2) {
                let at = |p: (f32, f32)| (x + p.0, y + p.1);
                glyph::paint_line(window, at(pair[0]), at(pair[1]), PEN, ink);
            }
        };
        match self {
            Caption::Minimize => lines(&[(0.0, 5.5), (s, 5.5)]),
            Caption::Maximize => {
                lines(&[(0.0, 0.5), (s, 0.5)]);
                lines(&[(0.0, s - 0.5), (s, s - 0.5)]);
                lines(&[(0.5, 0.0), (0.5, s)]);
                lines(&[(s - 0.5, 0.0), (s - 0.5, s)]);
            }
            Caption::Restore => {
                // The window in front, and the edge of the one behind it.
                lines(&[(0.0, 2.5), (s - 2.0, 2.5)]);
                lines(&[(0.0, s - 0.5), (s - 2.0, s - 0.5)]);
                lines(&[(0.5, 2.0), (0.5, s)]);
                lines(&[(s - 2.5, 2.0), (s - 2.5, s)]);
                lines(&[(2.0, 0.5), (s, 0.5)]);
                lines(&[(s - 0.5, 0.0), (s - 0.5, s - 2.0)]);
            }
            Caption::Close => {
                lines(&[(0.0, 0.0), (s, s)]);
                lines(&[(0.0, s), (s, 0.0)]);
            }
        }
    }
}

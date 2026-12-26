//! Dialogs drawn in the window, in the theme, in place of the system's: the
//! question box behind `Window::prompt`, and a file dialog.
//!
//! [`init`] once at startup; then every `window.prompt(..)` is a Lace
//! question box, and [`pick_path`] asks for a file to open, a file to save
//! or a folder:
//!
//! ```ignore
//! lace_widgets::dialogs::init(cx);
//!
//! let options = FileDialogOptions::save("Save As").dir(dir).name("graph.json").filter("Graphs", ["json"]);
//! let chosen = pick_path(options, window, cx);
//! cx.spawn(async move |_| if let Some(path) = chosen.await { .. })
//! ```
//!
//! Both sit over everything else in the window and take the keyboard until
//! they are answered. A title bar of the window's own
//! ([`TitleBar`](crate::controls::TitleBar)) stays free: the window can still
//! be moved.

mod file;
mod file_icons;
mod prompt;

use std::path::PathBuf;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::gpui::{
    black, div, px, AnyElement, App, AppContext as _, Div, Entity, FontWeight, Global, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, PromptLevel, RenderOnce, Role, SharedString, StatefulInteractiveElement,
    Styled, Task, Window,
};

use crate::controls::button::Handler;
use crate::controls::title_bar_height;
use crate::glyph;
use crate::style::{hsla, rules, ActiveStyle, State};

pub use file::{FileDialog, FileDialogOptions, FileMode};
pub use prompt::PromptBox;

/// The file dialog the next prompt shows: the window has one place for a
/// view over everything, and it is a prompt's.
struct NextDialog(Option<Entity<FileDialog>>);

impl Global for NextDialog {}

/// Draw the app's prompts ([`Window::prompt`]) in Lace's look, in the window.
pub fn init(cx: &mut App) {
    if cx.has_global::<NextDialog>() {
        return;
    }
    cx.set_global(NextDialog(None));
    cx.set_prompt_builder(|level, message, detail, actions, handle, window, cx| {
        if let Some(dialog) = cx.global_mut::<NextDialog>().0.take() {
            return handle.with_view(dialog, window, cx);
        }
        let view = cx.new(|cx| PromptBox::new(level, message, detail, actions, cx));
        handle.with_view(view, window, cx)
    });
}

/// Ask for a path in a [`FileDialog`]: `None` when the person cancels.
pub fn pick_path(options: FileDialogOptions, window: &mut Window, cx: &mut App) -> Task<Option<PathBuf>> {
    init(cx);
    let title = options.title.clone();
    let dialog = cx.new(|cx| FileDialog::new(options, window, cx));
    cx.global_mut::<NextDialog>().0 = Some(dialog.clone());
    let answer = window.prompt(PromptLevel::Info, &title, None, &["OK"], cx);
    cx.spawn(async move |cx| {
        answer.await.ok()?;
        dialog.read_with(cx, |d, _| d.chosen().map(PathBuf::from))
    })
}

/// The shade over the window below its title bar, with `panel` in its middle.
/// Nothing under it gets the pointer.
fn overlay(panel: impl IntoElement, window: &Window, cx: &App) -> Div {
    let theme = cx.theme();
    div().size_full().child(
        div()
            .absolute()
            .top(px(title_bar_height(window, cx)))
            .bottom_0()
            .left_0()
            .right_0()
            .p(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .bg(black().opacity(0.35))
            .font_family(theme.font_family.clone())
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(panel),
    )
}

/// Height of a dialog's title bar, px at font scale 1.
const FRAME_BAR: f32 = 32.0;

/// A dialog's box: a title bar as a panel's tabs have, with the title and a
/// close button, and what the dialog shows below it. For a dialog of the
/// app's own, which places it over the window itself.
///
/// ```ignore
/// DialogFrame::new("Plugins").width(px(640.)).on_close(|_, cx| ..).child(body)
/// ```
#[derive(IntoElement)]
pub struct DialogFrame {
    title: SharedString,
    width: Pixels,
    height: Option<Pixels>,
    selector: Option<&'static str>,
    on_close: Option<Handler>,
    children: Vec<AnyElement>,
}

impl DialogFrame {
    /// A dialog titled `title`.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            width: px(420.),
            height: None,
            selector: None,
            on_close: None,
            children: Vec::new(),
        }
    }

    /// Its width (default 420 px), no wider than the window.
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = width;
        self
    }

    /// A fixed height; else it is as high as what it shows.
    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    /// The name tests find its box by.
    pub fn selector(mut self, selector: &'static str) -> Self {
        self.selector = Some(selector);
        self
    }

    /// Show a close button, which runs `f`: what Esc does.
    pub fn on_close(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(std::rc::Rc::new(f));
        self
    }
}

impl ParentElement for DialogFrame {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for DialogFrame {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = cx.lace().clone();
        let k = style.font_scale;
        let (fill, line) = rules::popup(&style, State::NORMAL);
        let ink = hsla(style.active.window_text);
        // Inside the outline's 1 px.
        let radius = px((style.corner_radius - 1.0).max(0.0));
        let close = self.on_close.map(|f| {
            div()
                .id("dialog-close")
                .debug_selector(|| "dialog:close".into())
                .role(Role::Button)
                .aria_label("Close")
                .flex_none()
                .size(px(24. * k))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(style.control_radius))
                .hover(move |s| s.bg(ink.opacity(0.1)))
                .active(move |s| s.bg(ink.opacity(0.18)))
                .on_click(move |_, window, cx| f(window, cx))
                .child(glyph::glyph_box(12. * k, 12. * k, move |b, window, _| {
                    glyph::paint_cross(window, b, ink, 9. * k);
                }))
        });
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(FRAME_BAR * k))
            .pl(px(14.))
            .pr(px(5.))
            .rounded_t(radius)
            .bg(cx.theme().tokens.tab_bar)
            .border_b_1()
            .border_color(cx.theme().title_bar_border)
            .debug_selector(|| "dialog:title".into())
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(self.title))
            .children(close);
        let body =
            div().flex().flex_col().flex_1().min_h_0().gap(px(12.)).p(px(14.)).children(self.children);
        let frame = div()
            .flex()
            .flex_col()
            .w(self.width)
            .max_w_full()
            .max_h_full()
            .bg(hsla(fill))
            .border_1()
            .border_color(hsla(line))
            .rounded(px(style.corner_radius))
            .shadow_lg()
            .text_size(px(style.font_size))
            .text_color(ink)
            .child(bar)
            .child(body);
        let frame = match self.height {
            Some(h) => frame.h(h),
            None => frame,
        };
        match self.selector {
            Some(name) => frame.debug_selector(move || name.into()),
            None => frame,
        }
    }
}

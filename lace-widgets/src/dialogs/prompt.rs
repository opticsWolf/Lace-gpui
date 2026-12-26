//! The question box behind `Window::prompt`.

use gpui_kit::gpui::{
    div, prelude::FluentBuilder, px, App, Context, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, PromptButton, PromptLevel, PromptResponse, Render,
    SharedString, Styled, Window,
};

use super::{overlay, DialogFrame};
use crate::controls::status::tone_icon;
use crate::controls::{nth_id, PushButton, Tone};
use crate::style::{hsla, paint, tones, ActiveStyle, State};

/// A question over the window: a message, a detail, and a button per answer.
/// Enter gives the marked answer (the first, until Tab or an arrow key moves
/// on), Esc cancels.
pub struct PromptBox {
    level: PromptLevel,
    message: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    /// The answer Enter gives.
    at: usize,
    /// Whether the keyboard chose it: it shows the focus ring then.
    keyed: bool,
    focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for PromptBox {}

impl Focusable for PromptBox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PromptBox {
    pub(super) fn new(
        level: PromptLevel,
        message: &str,
        detail: Option<&str>,
        actions: &[PromptButton],
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            level,
            message: message.to_string().into(),
            detail: detail.map(|d| d.to_string().into()),
            actions: actions.to_vec(),
            at: 0,
            keyed: false,
            focus: cx.focus_handle(),
        }
    }

    /// The answer Esc gives: the cancel button, or the only one there is.
    fn cancel(&self) -> Option<usize> {
        self.actions.iter().position(PromptButton::is_cancel).or((self.actions.len() == 1).then_some(0))
    }

    /// What its title bar says: the message is the question itself.
    fn title(&self) -> &'static str {
        match self.level {
            _ if self.actions.len() > 1 => "Please Confirm",
            PromptLevel::Info => "Information",
            PromptLevel::Warning => "Warning",
            PromptLevel::Critical => "Error",
        }
    }

    fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let n = self.actions.len().max(1);
        let step = match ev.keystroke.key.as_str() {
            "enter" | "space" => return cx.emit(PromptResponse(self.at)),
            "escape" => {
                if let Some(ix) = self.cancel() {
                    cx.emit(PromptResponse(ix));
                }
                return;
            }
            "tab" if ev.keystroke.modifiers.shift => n - 1,
            "tab" | "right" | "down" => 1,
            "left" | "up" => n - 1,
            _ => return,
        };
        self.at = (self.at + step) % n;
        self.keyed = true;
        cx.notify();
    }
}

impl Render for PromptBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let tone = match self.level {
            PromptLevel::Info => Tone::Info,
            PromptLevel::Warning => Tone::Warning,
            PromptLevel::Critical => Tone::Danger,
        };
        let accent = tones::alert(&style, State::NORMAL, tone).accent;
        let ink = paint::on(&style, State::NORMAL, accent);
        let muted = hsla(paint::muted(&style, State::NORMAL));
        let buttons = self.actions.iter().enumerate().map(|(ix, action)| {
            let focused = self.keyed && ix == self.at;
            let handle = cx.entity().downgrade();
            let button = PushButton::new(nth_id(&"prompt".into(), "answer", ix), action.label().clone())
                .on_click(move |_, cx| {
                    let _ = handle.update(cx, |_, cx| cx.emit(PromptResponse(ix)));
                });
            let selector = format!("prompt:{}", action.label());
            div()
                .debug_selector(move || selector)
                .when(focused, |d| {
                    d.rounded(px(style.control_radius)).shadow(vec![ring(hsla(paint::focus_ring(&style, State::NORMAL)))])
                })
                .child(if ix == 0 { button.default_button() } else { button })
        });
        let text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(self.message.clone()))
            .children(self.detail.clone().map(|detail| div().text_color(muted).child(detail)));
        let mut frame =
            DialogFrame::new(self.title()).width(px(420. * style.font_scale)).selector("prompt");
        if let Some(ix) = self.cancel() {
            let handle = cx.entity().downgrade();
            frame = frame.on_close(move |_, cx| {
                let _ = handle.update(cx, |_, cx| cx.emit(PromptResponse(ix)));
            });
        }
        let body = frame
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(tone_icon(tone, hsla(accent), hsla(ink), 22.0 * style.font_scale))
                    .child(text),
            )
            .child(div().flex().flex_wrap().justify_end().gap(px(8.)).children(buttons));
        overlay(body, window, cx)
            .track_focus(&self.focus)
            .key_context("LacePrompt")
            .on_key_down(cx.listener(|this, ev, _, cx| {
                this.key(ev, cx);
                cx.stop_propagation();
            }))
    }
}

/// The keyboard's ring round a button.
fn ring(color: gpui_kit::gpui::Hsla) -> gpui_kit::gpui::BoxShadow {
    gpui_kit::gpui::BoxShadow {
        color,
        offset: gpui_kit::gpui::point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: false,
    }
}

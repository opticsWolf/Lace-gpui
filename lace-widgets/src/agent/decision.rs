//! `DecisionCard`: a pending approval with Allow / Deny / Always.
//!
//! ```ignore
//! DecisionCard::new("d1", DecisionRequest::new("Run `cargo test`?")
//!         .summary("The agent wants to run the test suite.")
//!         .preview(DecisionPreview::DryRun("cargo test --workspace".into())))
//!     .on_decide(|decision, _, _| { /* decision.resolve */ })
//! ```
//!
//! The card is a `RenderOnce` component like the other LaceStyle controls:
//! the host keeps the request and re-renders. It takes keyboard focus
//! (Tab), where `Y` allows, `N` or Escape denies and `A` always allows —
//! Enter is deliberately not bound, so a stray key cannot approve. Once
//! [`DecisionCard::resolved`] is set, the buttons give way to the outcome.

use std::rc::Rc;

use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::controls::{Interaction, PushButton, Tag, child_id};
use crate::style::paint;
use crate::style::tones::Tone;
use crate::style::{ActiveStyle, LaceStyle, hsla};

/// An answer to a decision request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Decision {
    /// Allow this once.
    Allow,
    /// Refuse.
    Deny,
    /// Allow this and every like it from now on.
    Always,
}

impl Decision {
    fn label(self) -> &'static str {
        match self {
            Decision::Allow => "Allowed",
            Decision::Deny => "Denied",
            Decision::Always => "Always allowed",
        }
    }

    fn tone(self) -> Tone {
        match self {
            Decision::Allow | Decision::Always => Tone::Success,
            Decision::Deny => Tone::Danger,
        }
    }
}

/// The decision a key press on a focused card stands for: `y` allow,
/// `n` / `escape` deny, `a` always (only when `always` is offered).
/// Modified keys (Ctrl, Alt, Cmd) never decide.
pub fn decision_for_key(key: &str, modified: bool, always: bool) -> Option<Decision> {
    if modified {
        return None;
    }
    match key {
        "y" => Some(Decision::Allow),
        "n" | "escape" => Some(Decision::Deny),
        "a" if always => Some(Decision::Always),
        _ => None,
    }
}

/// What a request previews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecisionPreview {
    /// A unified diff, lines coloured by kind.
    Diff(String),
    /// A dry run's output (the command and what it would do).
    DryRun(String),
    /// Any other text.
    Text(String),
}

/// A diff line's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLine {
    /// `+` added.
    Added,
    /// `-` removed.
    Removed,
    /// `@@` hunk header.
    Hunk,
    /// `+++` / `---` / `diff ` file header.
    Header,
    /// Unchanged context.
    Context,
}

/// The kind of unified-diff `line`.
pub fn diff_line_kind(line: &str) -> DiffLine {
    if line.starts_with("+++ ")
        || line.starts_with("--- ")
        || line.starts_with("diff ")
        || line.starts_with("index ")
    {
        DiffLine::Header
    } else if line.starts_with("@@") {
        DiffLine::Hunk
    } else if line.starts_with('+') {
        DiffLine::Added
    } else if line.starts_with('-') {
        DiffLine::Removed
    } else {
        DiffLine::Context
    }
}

/// A pending approval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionRequest {
    /// What is asked, one line.
    pub title: SharedString,
    /// Why, or what it will do.
    pub summary: Option<SharedString>,
    /// A diff or dry-run preview.
    pub preview: Option<DecisionPreview>,
    /// The kind of request (a tool name, "shell", "write"), shown as a tag.
    pub kind: Option<SharedString>,
}

impl DecisionRequest {
    /// A request titled `title`.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            summary: None,
            preview: None,
            kind: None,
        }
    }

    /// Add the rationale / summary.
    pub fn summary(mut self, summary: impl Into<SharedString>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Add a preview.
    pub fn preview(mut self, preview: DecisionPreview) -> Self {
        self.preview = Some(preview);
        self
    }

    /// Add a kind tag.
    pub fn kind(mut self, kind: impl Into<SharedString>) -> Self {
        self.kind = Some(kind.into());
        self
    }
}

type Decide = Rc<dyn Fn(Decision, &mut Window, &mut App)>;

/// Height a preview is clipped to, px.
const PREVIEW_MAX_H: f32 = 220.0;
/// Cap rendered diff lines per frame so multi-thousand-line patches stay
/// responsive inside the small preview box without nested `uniform_list`.
const MAX_PREVIEW_LINES: usize = 500;

/// The decision card. See the module docs.
#[derive(IntoElement)]
pub struct DecisionCard {
    id: ElementId,
    request: DecisionRequest,
    always: bool,
    disabled: bool,
    resolved: Option<Decision>,
    on_decide: Option<Decide>,
}

impl DecisionCard {
    /// A card for `request`, offering Allow, Deny and Always.
    pub fn new(id: impl Into<ElementId>, request: DecisionRequest) -> Self {
        Self {
            id: id.into(),
            request,
            always: true,
            disabled: false,
            resolved: None,
            on_decide: None,
        }
    }

    /// Offer "Always" (default on).
    pub fn allow_always(mut self, always: bool) -> Self {
        self.always = always;
        self
    }

    /// Disable the actions (a resolve in flight).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Show the request as resolved with `decision` (no actions).
    pub fn resolved(mut self, decision: Option<Decision>) -> Self {
        self.resolved = decision;
        self
    }

    /// Called with the decision taken.
    pub fn on_decide(mut self, f: impl Fn(Decision, &mut Window, &mut App) + 'static) -> Self {
        self.on_decide = Some(Rc::new(f));
        self
    }

    fn button(&self, d: Decision, label: &'static str) -> gpui_kit::gpui::Div {
        let tag = match d {
            Decision::Allow => "allow",
            Decision::Deny => "deny",
            Decision::Always => "always",
        };
        let b = PushButton::new(child_id(&self.id, tag), label).disabled(self.disabled);
        let b = match d {
            Decision::Allow => b.tone(Tone::Success),
            Decision::Deny => b.tone(Tone::Danger),
            Decision::Always => b,
        };
        let b = match self.on_decide.clone() {
            Some(f) => b.on_click(move |window, cx| f(d, window, cx)),
            None => b,
        };
        div()
            .debug_selector(move || format!("decision-{tag}"))
            .child(b)
    }
}

fn render_preview(
    preview: &DecisionPreview,
    card_id: &ElementId,
    style: &LaceStyle,
    mono: SharedString,
) -> AnyElement {
    let p = &style.active;
    let s = &style.status;
    let (label, text) = match preview {
        DecisionPreview::Diff(t) => ("Diff", t),
        DecisionPreview::DryRun(t) => ("Dry run", t),
        DecisionPreview::Text(t) => ("Preview", t),
    };
    let lines: Vec<AnyElement> = match preview {
        DecisionPreview::Diff(t) => {
            let mut rendered = Vec::new();
            let mut omitted = 0usize;
            for line in t.lines() {
                if rendered.len() >= MAX_PREVIEW_LINES {
                    omitted += 1;
                    continue;
                }
                let (fg, bg) = match diff_line_kind(line) {
                    DiffLine::Added => (s.success, Some(paint::mix(p.base, s.success, 0.14))),
                    DiffLine::Removed => (s.error, Some(paint::mix(p.base, s.error, 0.14))),
                    DiffLine::Hunk => (s.info, None),
                    DiffLine::Header => (p.placeholder, None),
                    DiffLine::Context => (p.text, None),
                };
                rendered.push(
                    div()
                        .w_full()
                        .px(px(8.))
                        .text_color(hsla(fg))
                        .when_some(bg, |d, b| d.bg(hsla(b)))
                        .child(SharedString::from(line.to_string()))
                        .into_any_element(),
                );
            }
            if omitted > 0 {
                rendered.push(
                    div()
                        .w_full()
                        .px(px(8.))
                        .text_color(hsla(p.placeholder))
                        .child(SharedString::from(format!(
                            "… {omitted} more lines not shown"
                        )))
                        .into_any_element(),
                );
            }
            rendered
        }
        _ => vec![
            div()
                .px(px(8.))
                .text_color(hsla(p.text))
                .child(SharedString::from(text.clone()))
                .into_any_element(),
        ],
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(style.small_font_size))
                .text_color(hsla(p.placeholder))
                .child(label),
        )
        .child(
            div()
                .id(child_id(card_id, "preview"))
                .debug_selector(|| "decision-preview".into())
                .w_full()
                .py(px(6.))
                .max_h(px(PREVIEW_MAX_H))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .rounded(px(style.control_radius))
                .bg(hsla(p.base))
                .font_family(mono)
                .text_size(px(style.small_font_size))
                .children(lines),
        )
        .into_any_element()
}

impl RenderOnce for DecisionCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = cx.lace().clone();
        let p = &style.active;
        let mono = cx.theme().mono_font_family.clone();
        let pending = self.resolved.is_none();
        let ix = Interaction::new(self.id.clone(), window, cx).focusable(&self.id, window, cx);
        let focused = ix.is_focused(window) && pending;
        let accent = if pending {
            style.status.warning
        } else {
            paint::mix(p.window, p.text, 0.18)
        };
        let line = if focused {
            p.accent
        } else {
            paint::mix(p.window, p.text, 0.18)
        };

        let actions = pending.then(|| {
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(6.))
                .child(self.button(Decision::Deny, "Deny (N)"))
                .when(self.always, |d| {
                    d.child(self.button(Decision::Always, "Always (A)"))
                })
                .child(self.button(Decision::Allow, "Allow (Y)"))
        });

        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(style.font_size))
                    .text_color(hsla(p.text))
                    .font_weight(gpui_kit::gpui::FontWeight::SEMIBOLD)
                    .debug_selector(|| "decision-title".into())
                    .child(self.request.title.clone()),
            )
            .when_some(self.request.kind.clone(), |d, k| {
                d.child(Tag::new(k).tone(Tone::Neutral).outline())
            })
            .when_some(self.resolved, |d, r| {
                d.child(Tag::new(r.label()).tone(r.tone()))
            });

        let label = format!(
            "{}: {}",
            if pending {
                "Approval needed"
            } else {
                "Decision"
            },
            self.request.title
        );
        let el = div()
            .id(self.id.clone())
            .role(Role::Group)
            .aria_label(SharedString::from(label))
            .w_full()
            .flex()
            .gap(px(10.))
            .p(px(10.))
            .rounded(px(style.frame_radius))
            .bg(hsla(p.window))
            .border_1()
            .border_color(hsla(line))
            // A pending request carries a warning stripe down its left edge.
            .child(div().flex_none().w(px(3.)).rounded(px(2.)).bg(hsla(accent)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(header)
                    .when_some(self.request.summary.clone(), |d, s| {
                        d.child(
                            div()
                                .text_size(px(style.font_size))
                                .text_color(hsla(p.placeholder))
                                .child(s),
                        )
                    })
                    .when_some(self.request.preview.as_ref(), |d, pv| {
                        d.child(render_preview(pv, &self.id, &style, mono.clone()))
                    })
                    .when_some(actions, |d, a| d.child(a)),
            );

        let el = ix.bind(el, !pending || self.disabled);
        match (pending && !self.disabled, self.on_decide.clone()) {
            (true, Some(f)) => {
                let always = self.always;
                el.on_key_down(move |ev, window, cx| {
                    let m = &ev.keystroke.modifiers;
                    let modified = m.control || m.alt || m.platform || m.function || m.shift;
                    if let Some(d) = decision_for_key(ev.keystroke.key.as_str(), modified, always) {
                        cx.stop_propagation();
                        f(d, window, cx);
                    }
                })
            }
            _ => el,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_to_decisions_and_enter_never_approves() {
        assert_eq!(decision_for_key("y", false, true), Some(Decision::Allow));
        assert_eq!(decision_for_key("n", false, true), Some(Decision::Deny));
        assert_eq!(
            decision_for_key("escape", false, true),
            Some(Decision::Deny)
        );
        assert_eq!(decision_for_key("a", false, true), Some(Decision::Always));
        assert_eq!(
            decision_for_key("a", false, false),
            None,
            "always not offered"
        );
        assert_eq!(decision_for_key("enter", false, true), None);
        assert_eq!(
            decision_for_key("y", true, true),
            None,
            "Ctrl+Y is someone else's"
        );
    }

    #[test]
    fn diff_lines_are_classified() {
        assert_eq!(diff_line_kind("+++ b/src/lib.rs"), DiffLine::Header);
        assert_eq!(diff_line_kind("--- a/src/lib.rs"), DiffLine::Header);
        assert_eq!(diff_line_kind("diff --git a/x b/x"), DiffLine::Header);
        assert_eq!(diff_line_kind("@@ -1,3 +1,4 @@"), DiffLine::Hunk);
        assert_eq!(diff_line_kind("+added"), DiffLine::Added);
        assert_eq!(diff_line_kind("+++added"), DiffLine::Added);
        assert_eq!(diff_line_kind("-removed"), DiffLine::Removed);
        assert_eq!(diff_line_kind("---removed"), DiffLine::Removed);
        assert_eq!(diff_line_kind("---"), DiffLine::Removed);
        assert_eq!(diff_line_kind(" context"), DiffLine::Context);
        assert_eq!(diff_line_kind(""), DiffLine::Context);
    }

    #[test]
    fn decisions_carry_their_outcome_label_and_tone() {
        assert_eq!(Decision::Allow.label(), "Allowed");
        assert_eq!(Decision::Always.tone(), Tone::Success);
        assert_eq!(Decision::Deny.tone(), Tone::Danger);
        let r = DecisionRequest::new("Write file?")
            .summary("why")
            .kind("write")
            .preview(DecisionPreview::Diff("+a".into()));
        assert_eq!(r.kind.as_deref(), Some("write"));
        assert!(matches!(r.preview, Some(DecisionPreview::Diff(_))));
    }
}

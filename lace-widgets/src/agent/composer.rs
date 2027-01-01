//! `PromptComposer`: a multi-line prompt input for an agent.
//!
//! ```ignore
//! let composer = cx.new(|cx| {
//!     PromptComposer::new("composer", window, cx)
//!         .submit_key(SubmitKey::Enter, cx)
//!         .modes(["Ask", "Plan", "Act"])
//! });
//! cx.subscribe(&composer, |_, ev, cx| match ev {
//!     ComposerEvent::Submit(s) => { /* prompt.submit */ }
//!     ComposerEvent::Cancel => { /* prompt.cancel */ }
//!     _ => {}
//! });
//! ```
//!
//! The text lives in a gpui-kit `TextareaState` drawn as a LaceStyle
//! [`TextEdit`]. The rest — the submit key, the submit modes, command
//! history, attachments and whether a run is active — is a
//! [`ComposerModel`], plain data the host can test without a window.
//!
//! Keys: with [`SubmitKey::Enter`], Enter submits and Shift+Enter breaks
//! the line; with [`SubmitKey::CtrlEnter`], Enter breaks the line. Ctrl+Enter
//! (Cmd+Enter on macOS) always submits. Up on the first line and Down on
//! the last walk the command history; Escape stops an active run.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::input::{
    Enter, Escape, InputEvent, MoveDown, MoveUp, Paste, Position, TextareaState,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::gpui::{
    App, AppContext as _, ClipboardEntry, Context, ElementId, Entity, EventEmitter, ExternalPaths,
    FocusHandle, Focusable, Image, InteractiveElement, IntoElement, ObjectFit, ParentElement, Render,
    Role, SharedString, StatefulInteractiveElement, Styled, StyledImage, Subscription, Window, div, img,
    prelude::FluentBuilder, px,
};

use crate::controls::{ComboBox, PushButton, TextEdit, ToolButton, child_id};
use crate::icons::{self, Svg};
use crate::style::paint;
use crate::style::tones::Tone;
use crate::style::{ActiveStyle, hsla};

/// Which key submits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubmitKey {
    /// Enter submits; Shift+Enter breaks the line.
    #[default]
    Enter,
    /// Ctrl+Enter (Cmd+Enter) submits; Enter breaks the line.
    CtrlEnter,
}

impl SubmitKey {
    fn hint(self) -> &'static str {
        match self {
            SubmitKey::Enter => "Enter to send · Shift+Enter for a new line",
            SubmitKey::CtrlEnter => "Ctrl+Enter to send · Enter for a new line",
        }
    }
}

/// Whether an Enter press submits under `key`: `secondary` is Ctrl / Cmd
/// held, `shift` is Shift held.
pub fn is_submit(key: SubmitKey, secondary: bool, shift: bool) -> bool {
    secondary || (key == SubmitKey::Enter && !shift)
}

/// A file or item attached to the prompt, shown as a removable chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    /// The host's key for it.
    pub id: SharedString,
    /// What the chip shows.
    pub label: SharedString,
    /// A second line for its tooltip / accessible label (size, path).
    pub detail: Option<SharedString>,
    /// A picture, shown small on the chip.
    pub thumbnail: Option<Arc<Image>>,
}

impl Attachment {
    /// An attachment keyed `id`, shown as `label`.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            thumbnail: None,
        }
    }

    /// Add a detail line.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Show `image` small on the chip.
    pub fn thumbnail(mut self, image: Arc<Image>) -> Self {
        self.thumbnail = Some(image);
        self
    }
}

/// Shell-style command history: the newest last, walked with Up / Down,
/// keeping the unsent draft to come back to.
#[derive(Clone, Debug)]
pub struct History {
    entries: VecDeque<String>,
    limit: usize,
    /// The entry showing while walking (`None`: the draft).
    cursor: Option<usize>,
    draft: String,
}

impl Default for History {
    fn default() -> Self {
        Self::new(100)
    }
}

impl History {
    /// An empty history keeping at most `limit` entries.
    pub fn new(limit: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            limit: limit.max(1),
            cursor: None,
            draft: String::new(),
        }
    }

    /// The entries, oldest first.
    pub fn entries(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether an entry (not the draft) is showing.
    pub fn is_browsing(&self) -> bool {
        self.cursor.is_some()
    }

    /// Record a sent prompt (blank ones and repeats of the newest are
    /// skipped) and stop walking.
    pub fn record(&mut self, text: &str) {
        self.cursor = None;
        self.draft.clear();
        if text.trim().is_empty() || self.entries.back().is_some_and(|last| last == text) {
            return;
        }
        self.entries.push_back(text.to_string());
        while self.entries.len() > self.limit {
            self.entries.pop_front();
        }
    }

    /// One step back from `current` (what the input holds). Returns the
    /// text to show, or `None` at the oldest entry.
    pub fn prev(&mut self, current: &str) -> Option<String> {
        let next = match self.cursor {
            None if self.entries.is_empty() => return None,
            None => {
                self.draft = current.to_string();
                self.entries.len() - 1
            }
            Some(0) => return None,
            Some(i) => i - 1,
        };
        self.cursor = Some(next);
        Some(self.entries[next].clone())
    }

    /// One step forward. Returns the text to show (the draft after the
    /// newest entry), or `None` when not walking.
    pub fn next(&mut self) -> Option<String> {
        let i = self.cursor?;
        if i + 1 < self.entries.len() {
            self.cursor = Some(i + 1);
            Some(self.entries[i + 1].clone())
        } else {
            self.cursor = None;
            Some(std::mem::take(&mut self.draft))
        }
    }

    /// Stop walking (the user edited the text).
    pub fn reset(&mut self) {
        self.cursor = None;
    }
}

/// A submitted prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submission {
    /// The text, as typed.
    pub text: String,
    /// The submit mode's index into [`ComposerModel::modes`], if any.
    pub mode: Option<usize>,
    /// The attachments sent with it.
    pub attachments: Vec<Attachment>,
}

/// The composer's state apart from its text.
#[derive(Clone, Debug, Default)]
pub struct ComposerModel {
    /// Command history.
    pub history: History,
    attachments: Vec<Attachment>,
    modes: Vec<SharedString>,
    mode: usize,
    /// Which key submits.
    pub submit_key: SubmitKey,
    running: bool,
    allow_submit_while_running: bool,
}

impl ComposerModel {
    /// An idle composer with no modes, attachments or history.
    pub fn new() -> Self {
        Self::default()
    }

    /// The attachments.
    pub fn attachments(&self) -> &[Attachment] {
        &self.attachments
    }

    /// Attach `a`, replacing one with the same id.
    pub fn add_attachment(&mut self, a: Attachment) {
        match self.attachments.iter_mut().find(|x| x.id == a.id) {
            Some(x) => *x = a,
            None => self.attachments.push(a),
        }
    }

    /// Remove the attachment `id`; returns it.
    pub fn remove_attachment(&mut self, id: &str) -> Option<Attachment> {
        let ix = self.attachments.iter().position(|a| a.id.as_ref() == id)?;
        Some(self.attachments.remove(ix))
    }

    /// The submit modes.
    pub fn modes(&self) -> &[SharedString] {
        &self.modes
    }

    /// Set the submit modes (the selection is kept in range).
    pub fn set_modes(&mut self, modes: Vec<SharedString>) {
        self.modes = modes;
        self.mode = self.mode.min(self.modes.len().saturating_sub(1));
    }

    /// The selected mode's index, if there are modes.
    pub fn mode(&self) -> Option<usize> {
        (!self.modes.is_empty()).then_some(self.mode)
    }

    /// Select mode `ix`; returns whether it changed.
    pub fn set_mode(&mut self, ix: usize) -> bool {
        if ix >= self.modes.len() || ix == self.mode {
            return false;
        }
        self.mode = ix;
        true
    }

    /// Whether a run is active (Stop is shown; submit is blocked unless
    /// [`Self::allow_submit_while_running`] is enabled).
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Mark a run active or not.
    pub fn set_running(&mut self, running: bool) {
        self.running = running;
    }

    /// Whether prompts can be submitted (and submit modes switched) while a
    /// run is active (for Queue / Steer / Interrupt workflows).
    pub fn allow_submit_while_running(&self) -> bool {
        self.allow_submit_while_running
    }

    /// Allow or block submitting (and mode switching) while a run is active.
    pub fn set_allow_submit_while_running(&mut self, allow: bool) {
        self.allow_submit_while_running = allow;
    }

    /// Whether `text` can be sent now.
    pub fn can_submit(&self, text: &str) -> bool {
        (!self.running || self.allow_submit_while_running)
            && (!text.trim().is_empty() || !self.attachments.is_empty())
    }

    /// Send `text`: records it in the history and takes the attachments.
    /// `None` when there is nothing to send, or while a run is active and
    /// [`Self::allow_submit_while_running`] is false.
    pub fn submit(&mut self, text: &str) -> Option<Submission> {
        if !self.can_submit(text) {
            return None;
        }
        self.history.record(text);
        Some(Submission {
            text: text.to_string(),
            mode: self.mode(),
            attachments: std::mem::take(&mut self.attachments),
        })
    }

    /// Restore a failed submission's attachments and mode (preserving any
    /// newly attached items without duplicating ids).
    pub fn restore(&mut self, submission: Submission) {
        let mut restored = submission.attachments;
        for existing in std::mem::take(&mut self.attachments) {
            if !restored.iter().any(|a| a.id == existing.id) {
                restored.push(existing);
            }
        }
        self.attachments = restored;
        if let Some(mode) = submission.mode {
            self.set_mode(mode);
        }
    }
}

/// What a [`PromptComposer`] tells its host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposerEvent {
    /// A prompt was sent.
    Submit(Submission),
    /// The stop button (or Escape) was pressed while a run is active.
    Cancel,
    /// The submit mode changed.
    ModeChanged(usize),
    /// An attachment chip was removed.
    AttachmentRemoved(Attachment),
    /// The attach button was pressed: let the person choose files
    /// ([`PromptComposer::accept_files`]).
    AttachRequested,
    /// Files were dropped here or pasted.
    FilesOffered(Vec<PathBuf>),
    /// A picture was pasted.
    PicturePasted(Arc<Image>),
}

/// The prompt composer. See the module docs.
pub struct PromptComposer {
    id: ElementId,
    editor: Entity<TextareaState>,
    model: ComposerModel,
    rows: usize,
    files: bool,
    fill: bool,
    _subscription: Subscription,
}

impl EventEmitter<ComposerEvent> for PromptComposer {}

impl Focusable for PromptComposer {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

impl PromptComposer {
    /// An idle composer, Enter to submit.
    pub fn new(id: impl Into<ElementId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .submit_on_enter(true)
                .placeholder("Message…")
        });
        let _subscription = cx.subscribe_in(
            &editor,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { secondary, shift } => {
                    if is_submit(this.model.submit_key, *secondary, *shift) {
                        this.submit(window, cx);
                    }
                }
                InputEvent::Change => this.model.history.reset(),
                _ => {}
            },
        );
        Self {
            id: id.into(),
            editor,
            model: ComposerModel::new(),
            rows: 4,
            files: false,
            fill: false,
            _subscription,
        }
    }

    /// Choose the submit key.
    pub fn submit_key(mut self, key: SubmitKey, cx: &mut Context<Self>) -> Self {
        self.set_submit_key(key, cx);
        self
    }

    /// Change the submit key.
    pub fn set_submit_key(&mut self, key: SubmitKey, cx: &mut Context<Self>) {
        self.model.submit_key = key;
        self.sync_editor_submit_on_enter(cx);
        cx.notify();
    }

    /// Allow or block submitting (and switching modes) while a run is active.
    /// When enabled, Stop renders alongside Send and `Escape` still cancels.
    pub fn allow_submit_while_running(mut self, allow: bool, cx: &mut Context<Self>) -> Self {
        self.set_allow_submit_while_running(allow, cx);
        self
    }

    /// Change whether submitting (and switching modes) is allowed while running.
    pub fn set_allow_submit_while_running(&mut self, allow: bool, cx: &mut Context<Self>) {
        self.model.set_allow_submit_while_running(allow);
        self.sync_editor_submit_on_enter(cx);
        cx.notify();
    }

    fn sync_editor_submit_on_enter(&self, cx: &mut Context<Self>) {
        let submit_on_enter = self.model.submit_key == SubmitKey::Enter
            && (!self.model.is_running() || self.model.allow_submit_while_running());
        self.editor
            .update(cx, |e, cx| e.set_submit_on_enter(submit_on_enter, cx));
    }

    /// Offer submit modes ("Ask", "Plan", "Act", …) in a selector.
    pub fn modes(mut self, modes: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.model
            .set_modes(modes.into_iter().map(Into::into).collect());
        self
    }

    /// Take files: an attach button, and pasted or dropped files and pictures,
    /// all handed to the host as [`ComposerEvent`]s. It adds the chips.
    pub fn accept_files(mut self, accept: bool) -> Self {
        self.files = accept;
        self
    }

    /// Offer the host what the clipboard holds apart from text. Returns whether
    /// there was anything.
    fn paste_files(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(item) = cx.read_from_clipboard() else { return false };
        if item.text().is_some_and(|text| !text.trim().is_empty()) {
            return false;
        }
        let mut found = false;
        for entry in item.into_entries() {
            let event = match entry {
                ClipboardEntry::Image(image) => ComposerEvent::PicturePasted(Arc::new(image)),
                ClipboardEntry::ExternalPaths(paths) => {
                    ComposerEvent::FilesOffered(paths.paths().to_vec())
                }
                ClipboardEntry::String(_) => continue,
            };
            found = true;
            cx.emit(event);
        }
        found
    }

    /// Height of the text area in lines.
    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = rows.max(1);
        self
    }

    /// Take the height that is left in a flex column, the text box growing
    /// with it, on the background of what it stands in. It needs the height
    /// of two rows at least; where there is less, the host scrolls.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Placeholder text.
    pub fn placeholder(
        self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = text.into();
        self.editor
            .update(cx, |e, cx| e.set_placeholder(text, window, cx));
        self
    }

    /// The state behind the composer.
    pub fn model(&self) -> &ComposerModel {
        &self.model
    }

    /// The text field's state (focus, selection, custom key handling).
    pub fn editor(&self) -> &Entity<TextareaState> {
        &self.editor
    }

    /// The current text.
    pub fn text(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }

    /// Replace the text.
    pub fn set_text(
        &mut self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.into();
        self.editor
            .update(cx, |e, cx| e.set_value(text, window, cx));
        cx.notify();
    }

    /// Mark a run active (shows Stop; refuses submit unless
    /// [`Self::allow_submit_while_running`] is enabled).
    pub fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        self.model.set_running(running);
        self.sync_editor_submit_on_enter(cx);
        cx.notify();
    }

    /// Attach `a` (a chip with a remove button).
    pub fn add_attachment(&mut self, a: Attachment, cx: &mut Context<Self>) {
        self.model.add_attachment(a);
        cx.notify();
    }

    /// Remove attachment `id`, emitting [`ComposerEvent::AttachmentRemoved`].
    pub fn remove_attachment(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(a) = self.model.remove_attachment(id) {
            cx.emit(ComposerEvent::AttachmentRemoved(a));
            cx.notify();
        }
    }

    /// Select submit mode `ix`, emitting [`ComposerEvent::ModeChanged`].
    pub fn set_mode(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.model.set_mode(ix) {
            cx.emit(ComposerEvent::ModeChanged(ix));
            cx.notify();
        }
    }

    /// Send the current text (as Enter would): emits
    /// [`ComposerEvent::Submit`] and clears the field. Does nothing when there
    /// is nothing to send, or while a run is active unless
    /// [`Self::allow_submit_while_running`] is enabled.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx);
        if let Some(s) = self.model.submit(&text) {
            self.editor.update(cx, |e, cx| e.set_value("", window, cx));
            cx.emit(ComposerEvent::Submit(s));
            cx.notify();
        }
    }

    /// Restore a failed submission's text, mode and attachments so a host can
    /// recover cleanly when `prompt.submit` fails.
    pub fn restore(&mut self, submission: Submission, window: &mut Window, cx: &mut Context<Self>) {
        let text = submission.text.clone();
        self.model.restore(submission);
        self.set_text(text, window, cx);
    }

    /// Stop the active run (as the stop button would).
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.model.is_running() {
            cx.emit(ComposerEvent::Cancel);
        }
    }

    /// Show the previous history entry; returns whether one was shown.
    pub fn history_prev(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let current = self.text(cx);
        match self.model.history.prev(&current) {
            Some(text) => {
                self.show_history(text, window, cx);
                true
            }
            None => false,
        }
    }

    /// Show the next history entry (or the draft); returns whether the
    /// text changed.
    pub fn history_next(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.model.history.next() {
            Some(text) => {
                self.show_history(text, window, cx);
                true
            }
            None => false,
        }
    }

    fn show_history(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        // `set_value` emits no `Change`, so the walk is not reset.
        let single_line_end = (!text.contains('\n')).then(|| text.encode_utf16().count() as u32);
        self.editor.update(cx, |e, cx| {
            e.set_value(text, window, cx);
            // Place caret at the end of recalled single-line prompts instead of 0..0.
            if let Some(col) = single_line_end {
                e.set_cursor_position(Position::new(0, col), window, cx);
            }
        });
        cx.notify();
    }

    fn editor_accepts_composer_keys(&self, window: &Window, cx: &App) -> bool {
        let e = self.editor.read(cx);
        e.focus_handle(cx).is_focused(window) && !e.is_composing()
    }

    fn caret_line(&self, cx: &App) -> (u32, u32) {
        let e = self.editor.read(cx);
        let last = e.value().matches('\n').count() as u32;
        (e.cursor_position().line, last)
    }
}

impl Render for PromptComposer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let p = &style.active;
        let running = self.model.is_running();
        let allow_mid_run = self.model.allow_submit_while_running();
        let can_send = self.model.can_submit(&self.text(cx));
        let line_h = style.font_size * 1.5;
        let rows = if self.fill { self.rows.min(2) } else { self.rows };
        let text_h = line_h * rows as f32 + 12.0;

        let chips = self.model.attachments().iter().enumerate().map(|(i, a)| {
            let id = a.id.clone();
            let label = match &a.detail {
                Some(d) => format!("Attachment {}, {d}", a.label),
                None => format!("Attachment {}", a.label),
            };
            div()
                .id(ElementId::NamedChild(
                    std::sync::Arc::new(self.id.clone()),
                    format!("chip{i}").into(),
                ))
                .role(Role::Group)
                .aria_label(SharedString::from(label))
                .flex()
                .items_center()
                .gap(px(4.))
                .h(px(22.))
                .pl(px(8.))
                .pr(px(2.))
                .rounded(px(style.control_radius.min(6.0)))
                .bg(hsla(paint::mix(p.window, p.accent, 0.14)))
                .border_1()
                .border_color(hsla(paint::mix(p.window, p.accent, 0.4)))
                .text_size(px(style.small_font_size))
                .text_color(hsla(p.text))
                .children(a.thumbnail.clone().map(|image| {
                    img(image).size(px(16.)).flex_none().rounded(px(2.)).object_fit(ObjectFit::Cover)
                }))
                .child(div().max_w(px(220.)).truncate().child(a.label.clone()))
                .child(
                    div()
                        .id(ElementId::NamedChild(
                            std::sync::Arc::new(self.id.clone()),
                            format!("chip{i}-remove").into(),
                        ))
                        .role(Role::Button)
                        .aria_label(SharedString::from(format!("Remove {}", a.label)))
                        .w(px(16.))
                        .h(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(3.))
                        .cursor_pointer()
                        .text_color(hsla(p.placeholder))
                        .hover(|d| d.bg(hsla(paint::mix(p.window, p.text, 0.12))))
                        .debug_selector({
                            let id = id.clone();
                            move || format!("composer-remove-{id}")
                        })
                        .child("×")
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.remove_attachment(&id, cx)),
                        ),
                )
        });

        let modes = (self.model.modes().len() > 1).then(|| {
            ComboBox::new(child_id(&self.id, "mode"), self.model.modes().to_vec())
                .selected(self.model.mode())
                .disabled(running && !allow_mid_run)
                .on_select({
                    let this = cx.entity().downgrade();
                    move |ix, _, cx| {
                        if let Some(e) = this.upgrade() {
                            e.update(cx, |c, cx| c.set_mode(ix, cx));
                        }
                    }
                })
        });

        let stop_button = || {
            let this = cx.entity().downgrade();
            PushButton::new(child_id(&self.id, "stop"), "Stop")
                .tone(Tone::Danger)
                .on_click(move |_, cx| {
                    if let Some(e) = this.upgrade() {
                        e.update(cx, |c, cx| c.cancel(cx));
                    }
                })
        };
        let send_button = || {
            let this = cx.entity().downgrade();
            PushButton::new(child_id(&self.id, "send"), "Send")
                .default_button()
                .disabled(!can_send)
                .on_click(move |window, cx| {
                    if let Some(e) = this.upgrade() {
                        e.update(cx, |c, cx| c.submit(window, cx));
                    }
                })
        };
        let actions = if running && allow_mid_run {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .debug_selector(|| "composer-stop".into())
                        .child(stop_button()),
                )
                .child(
                    div()
                        .debug_selector(|| "composer-send".into())
                        .child(send_button()),
                )
        } else if running {
            div()
                .debug_selector(|| "composer-stop".into())
                .child(stop_button())
        } else {
            div()
                .debug_selector(|| "composer-send".into())
                .child(send_button())
        };

        let attach = self.files.then(|| {
            let this = cx.entity().downgrade();
            let icon = icons::icon(Svg::from(&include_bytes!("../icons/paperclip.svg")[..]), 16.0);
            div()
                .id(child_id(&self.id, "attach-tip"))
                .debug_selector(|| "composer-attach".into())
                .tooltip(|window, cx| Tooltip::new("Attach a picture or a text file").build(window, cx))
                .child(
                    ToolButton::new(child_id(&self.id, "attach"), "Attach")
                        .icon(icon(hsla(p.text)))
                        .auto_raise()
                        .on_click(move |_, cx| {
                            let _ = this.update(cx, |_, cx| cx.emit(ComposerEvent::AttachRequested));
                        }),
                )
        });

        let _ = window;
        div()
            .id(self.id.clone())
            .key_context("PromptComposer")
            .role(Role::Group)
            .aria_label("Prompt composer")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(6.))
            .when(self.fill, |d| d.flex_grow_1().flex_shrink_0())
            .when(!self.fill, |d| d.bg(hsla(p.window)))
            .when(self.files, |d| {
                let over = hsla(paint::mix(p.window, p.accent, 0.18));
                d.drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(over)).on_drop(cx.listener(
                    |_, paths: &ExternalPaths, _, cx| {
                        cx.emit(ComposerEvent::FilesOffered(paths.paths().to_vec()))
                    },
                ))
            })
            .when(!self.model.attachments().is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap(px(4.)).children(chips))
            })
            .child(
                // Scope action capture to the TextEdit wrapper and skip while
                // composing IME text or unfocused, so mode ComboBox navigation
                // and IME dismissal are never hijacked.
                div()
                    .w_full()
                    .debug_selector(|| "composer-text".into())
                    .map(|d| {
                        if self.fill {
                            d.flex_1().min_h(px(text_h))
                        } else {
                            d.h(px(text_h))
                        }
                    })
                    .capture_action(cx.listener(|this, action: &Enter, window, cx| {
                        if this.editor_accepts_composer_keys(window, cx)
                            && is_submit(this.model.submit_key, action.secondary, action.shift)
                            && (!this.model.is_running() || this.model.allow_submit_while_running())
                        {
                            cx.stop_propagation();
                            this.submit(window, cx);
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                        if this.files
                            && this.editor_accepts_composer_keys(window, cx)
                            && this.paste_files(cx)
                        {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                        if !this.editor_accepts_composer_keys(window, cx) {
                            return;
                        }
                        let (line, _) = this.caret_line(cx);
                        if line == 0 && this.history_prev(window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                        if !this.editor_accepts_composer_keys(window, cx) {
                            return;
                        }
                        let (line, last) = this.caret_line(cx);
                        if line == last
                            && this.model.history.is_browsing()
                            && this.history_next(window, cx)
                        {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                        if this.editor_accepts_composer_keys(window, cx) && this.model.is_running()
                        {
                            this.cancel(cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(TextEdit::new(child_id(&self.id, "text"), &self.editor)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children(attach)
                    .when_some(modes, |d, m| d.child(div().w(px(120.)).child(m)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(style.small_font_size))
                            .text_color(hsla(p.placeholder))
                            .child(if running && allow_mid_run {
                                match self.model.submit_key {
                                    SubmitKey::Enter => "Running… Enter to send · Esc to stop",
                                    SubmitKey::CtrlEnter => {
                                        "Running… Ctrl+Enter to send · Esc to stop"
                                    }
                                }
                            } else if running {
                                "Running… Esc to stop"
                            } else {
                                self.model.submit_key.hint()
                            }),
                    )
                    .child(actions),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_keys_follow_the_mode() {
        assert!(is_submit(SubmitKey::Enter, false, false), "Enter sends");
        assert!(
            !is_submit(SubmitKey::Enter, false, true),
            "Shift+Enter breaks the line"
        );
        assert!(
            is_submit(SubmitKey::Enter, true, false),
            "Ctrl+Enter always sends"
        );
        assert!(
            !is_submit(SubmitKey::CtrlEnter, false, false),
            "Enter breaks the line"
        );
        assert!(!is_submit(SubmitKey::CtrlEnter, false, true));
        assert!(is_submit(SubmitKey::CtrlEnter, true, false));
    }

    #[test]
    fn history_walks_back_and_returns_to_the_draft() {
        let mut h = History::new(10);
        assert_eq!(h.prev("draft"), None, "nothing to walk");
        h.record("one");
        h.record("two");
        h.record("two");
        h.record("   ");
        assert_eq!(
            h.entries().collect::<Vec<_>>(),
            vec!["one", "two"],
            "blanks and repeats skipped"
        );
        assert_eq!(h.next(), None, "not walking");
        assert_eq!(h.prev("my draft").as_deref(), Some("two"));
        assert!(h.is_browsing());
        assert_eq!(h.prev("two").as_deref(), Some("one"));
        assert_eq!(h.prev("one"), None, "the oldest stays");
        assert_eq!(h.next().as_deref(), Some("two"));
        assert_eq!(h.next().as_deref(), Some("my draft"), "back to the draft");
        assert!(!h.is_browsing());
        assert_eq!(h.next(), None);
    }

    #[test]
    fn history_is_bounded_and_reset_by_edits() {
        let mut h = History::new(2);
        for t in ["a", "b", "c"] {
            h.record(t);
        }
        assert_eq!(h.entries().collect::<Vec<_>>(), vec!["b", "c"]);
        assert_eq!(h.prev("").as_deref(), Some("c"));
        h.reset();
        assert!(!h.is_browsing());
        assert_eq!(
            h.prev("edited").as_deref(),
            Some("c"),
            "a new walk starts from the newest"
        );
    }

    #[test]
    fn attachments_add_replace_remove_and_travel_with_the_submission() {
        let mut m = ComposerModel::new();
        m.add_attachment(Attachment::new("f1", "a.txt"));
        m.add_attachment(Attachment::new("f2", "b.txt").detail("2 KiB"));
        m.add_attachment(Attachment::new("f1", "a2.txt"));
        assert_eq!(
            m.attachments()
                .iter()
                .map(|a| a.label.as_ref())
                .collect::<Vec<_>>(),
            vec!["a2.txt", "b.txt"]
        );
        assert_eq!(m.remove_attachment("nope"), None);
        assert_eq!(
            m.remove_attachment("f1").map(|a| a.label),
            Some("a2.txt".into())
        );
        assert!(m.can_submit(""), "an attachment alone can be sent");
        let s = m.submit("").unwrap();
        assert_eq!(s.attachments.len(), 1);
        assert!(m.attachments().is_empty(), "attachments are taken");
        assert!(m.history.is_empty(), "a blank prompt is not recorded");
    }

    #[test]
    fn running_blocks_submit_and_modes_stay_in_range() {
        let mut m = ComposerModel::new();
        assert_eq!(m.mode(), None);
        assert_eq!(m.submit("  "), None, "nothing to send");
        m.set_modes(vec!["Ask".into(), "Act".into()]);
        assert_eq!(m.mode(), Some(0));
        assert!(m.set_mode(1));
        assert!(!m.set_mode(1), "unchanged");
        assert!(!m.set_mode(5), "out of range");
        m.set_running(true);
        assert_eq!(m.submit("hello"), None);
        m.set_running(false);
        let s = m.submit("hello").unwrap();
        assert_eq!((s.text.as_str(), s.mode), ("hello", Some(1)));
        assert_eq!(m.history.entries().collect::<Vec<_>>(), vec!["hello"]);
        m.set_modes(vec!["Only".into()]);
        assert_eq!(m.mode(), Some(0), "selection clamped");
    }

    #[test]
    fn allow_submit_while_running_permits_mid_run_submission() {
        let mut m = ComposerModel::new();
        m.set_modes(vec!["Queue".into(), "Steer".into(), "Interrupt".into()]);
        m.set_running(true);
        assert!(!m.allow_submit_while_running());
        assert!(!m.can_submit("follow-up"));
        m.set_allow_submit_while_running(true);
        assert!(m.allow_submit_while_running());
        assert!(m.can_submit("follow-up"));
        assert!(m.set_mode(1));
        let s = m.submit("follow-up").unwrap();
        assert_eq!((s.text.as_str(), s.mode), ("follow-up", Some(1)));
        assert!(m.is_running());
        assert_eq!(m.history.entries().collect::<Vec<_>>(), vec!["follow-up"]);
        m.set_allow_submit_while_running(false);
        assert!(!m.can_submit("blocked again"));
    }

    #[test]
    fn restore_recovers_attachments_and_mode_without_duplicating() {
        let mut m = ComposerModel::new();
        m.set_modes(vec!["Ask".into(), "Act".into()]);
        m.set_mode(1);
        m.add_attachment(Attachment::new("f1", "old.rs"));
        m.add_attachment(Attachment::new("f2", "shared.rs"));
        let sent = m.submit("try this").unwrap();
        assert!(m.attachments().is_empty());

        m.set_mode(0);
        m.add_attachment(Attachment::new("f2", "newer.rs"));
        m.add_attachment(Attachment::new("f3", "extra.rs"));
        m.restore(sent);

        assert_eq!(m.mode(), Some(1));
        assert_eq!(
            m.attachments()
                .iter()
                .map(|a| (a.id.as_ref(), a.label.as_ref()))
                .collect::<Vec<_>>(),
            vec![("f1", "old.rs"), ("f2", "shared.rs"), ("f3", "extra.rs")]
        );
    }
}

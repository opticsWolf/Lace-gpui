//! Agent / workbench widgets: the generic building blocks of an agent UI.
//!
//! - [`TranscriptView`] — an append-only, virtualised transcript of
//!   messages, tool calls, citations and status markers, with byte-exact
//!   streaming deltas, message actions, branch lines and a scrollbar, plus
//!   tool-call folding over a lazily fetched blob.
//! - [`PromptComposer`] — a multi-line prompt input with submit modes,
//!   command history, attachment chips and a stop action while a run is
//!   active.
//! - [`DecisionCard`] — a pending approval with Allow / Deny / Always and
//!   an optional diff or dry-run preview.
//!
//! The widgets know nothing of any agent, wire protocol or contract: a host
//! binds them by calling their methods and listening to their events (or
//! callbacks). The state behind each one ([`TranscriptModel`],
//! [`ComposerModel`], [`decision_for_key`]) is plain data, testable without
//! a window.

pub mod branches;
pub mod composer;
pub mod decision;
pub mod picture;
pub mod transcript;

#[cfg(test)]
mod smoke;

pub use branches::BranchLine;
pub use composer::{
    Attachment, ComposerEvent, ComposerModel, History, PromptComposer, Submission, SubmitKey,
    is_submit,
};
pub use decision::{
    Decision, DecisionCard, DecisionPreview, DecisionRequest, DiffLine, decision_for_key,
    diff_line_kind,
};
pub use picture::{Picture, PictureInfo, read_picture, svg_is_self_contained};
pub use transcript::{
    Block, CHUNK_BYTES, ChunkRequest, Citation, Entry, EntryId, EntryKind, MessageAction,
    MessageActions, PREVIEW_BYTES, Role, StatusKind, ToolOutput, ToolStatus, TranscriptError,
    TranscriptEvent, TranscriptModel, TranscriptView, format_bytes, preview_cut, split_fences,
    valid_utf8_prefix,
};

//! `TranscriptView`: an append-only, virtualised agent transcript.
//!
//! ```ignore
//! let transcript = cx.new(|cx| TranscriptView::new("transcript", cx));
//! let id = transcript.update(cx, |t, cx| t.push_message(Role::Assistant, "", cx));
//! // ... for each streamed delta:
//! transcript.update(cx, |t, cx| t.append_delta(id, delta, cx)).ok();
//! // Large tool output arrives as a preview plus a blob hash:
//! let call = transcript.update(cx, |t, cx| t.push_tool_call("grep", "pattern=foo", cx));
//! transcript.update(cx, |t, cx| t.set_tool_output(call, ToolOutput::offloaded(preview, size, "text/plain", hash), cx));
//! cx.subscribe(&transcript, |_, ev, cx| if let TranscriptEvent::FetchChunk(req) = ev { /* blob.get */ });
//! ```
//!
//! The state is a [`TranscriptModel`]: entries in order, each with a
//! stable [`EntryId`]. Entries are only ever appended (live) or prepended
//! (scrollback from history), never reordered, so ids map to indices in
//! O(1). A streaming delta is concatenated byte for byte onto its message
//! and only that row is re-measured; the list itself is never rebuilt.
//!
//! Tool output follows the "large content never rides the RPC" rule: an
//! output above [`PREVIEW_BYTES`] carries only a preview, its size and a
//! blob key. Folded, the row shows the preview. Expanded, the model asks
//! for the rest in [`CHUNK_BYTES`] chunks ([`ChunkRequest`]), which the host
//! answers with [`TranscriptView::supply_chunk`] (or
//! [`TranscriptView::supply_chunk_for`] with the request generation so stale
//! in-flight chunks after [`TranscriptView::release_chunks`] are ignored).
//! Chunks must arrive in order and are joined byte-exact. Chunk caching by
//! blob hash and automatic scroll-distance eviction are host-managed: each
//! [`ToolOutput`] owns its fetched bytes until the host calls
//! [`TranscriptView::release_chunks`].
//!
//! Rows are virtualised with gpui's variable-height `list`, following the
//! tail while the view is scrolled to the bottom. Message bodies render as
//! Markdown on `lace-markdown-gpui`'s `ChatMarkdown` with the `markdown`
//! feature; without it (or with [`TranscriptView::markdown`] off) they
//! fall back to plain text with fenced code blocks in a monospace box.
//!
//! An entry may show pictures ([`TranscriptView::set_pictures`]): cards below a
//! message, or inside an expanded tool call (see [`super::picture`]).
//!
//! An entry may carry the time it happened ([`TranscriptView::set_time`]):
//! shown as the time of day, with the date before it on any other day.
//!
//! Message rows offer the actions selected by [`TranscriptView::set_actions`]:
//! Copy writes the source text and shows a short check, while the other
//! actions emit [`TranscriptEvent::Message`]. Several branches can share the
//! beginning of a conversation: [`TranscriptView::set_branches`] draws their
//! lines in a left gutter and emits [`TranscriptEvent::BranchClicked`]. Long
//! transcripts have a draggable scrollbar in a lane beside the rows. The view
//! leaves its background to the panel that hosts it.

use std::fmt;
use std::rc::Rc;

use gpui_kit::component::scroll::{Scrollbar as KitScrollbar, ScrollbarMode};
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::gpui::{
    AnyElement, App, ClipboardItem, Context, ElementId, EventEmitter, FocusHandle, Focusable,
    FollowMode, FontWeight, InteractiveElement, IntoElement, ListAlignment, ListState, ParentElement,
    Render, Role as AccessRole, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div,
    list, prelude::FluentBuilder, px, relative, uniform_list,
};

use lace_gpui::color::Rgba;

use super::branches::{self, BranchLine};
use super::picture::{Picture, Pictures};
use crate::controls::{Link, Interaction, Tag, apply_face, child_id};
use crate::glyph::{self, Dir};
use crate::icons::{self, Svg};
use crate::style::paint;
use crate::style::rules::{self, ButtonKind};
use crate::style::tones::Tone;
use crate::style::{ActiveStyle, LaceStyle, hsla};

/// Largest preview of an offloaded output, bytes (the first 4 KiB).
pub const PREVIEW_BYTES: usize = 4 * 1024;
/// Largest chunk asked for when an offloaded output expands, bytes.
pub const CHUNK_BYTES: usize = 256 * 1024;

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

/// `text` cut back to at most `max` bytes, ending on a whole UTF-8
/// character.
pub fn preview_cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The longest prefix of `bytes` that is valid UTF-8 (a chunk boundary may
/// split a character; the rest shows once the next chunk arrives).
pub fn valid_utf8_prefix(bytes: &[u8]) -> &str {
    match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => {
            let valid = e.valid_up_to();
            // A genuinely invalid sequence (not just a split one) stops here
            // too; the host's bytes are shown up to it.
            std::str::from_utf8(&bytes[..valid]).unwrap_or_default()
        }
    }
}

/// A byte count for people: `512 B`, `4.0 KiB`, `1.5 MiB`.
pub fn format_bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64 / 1024.0;
    let mut unit = 0;
    while v >= 1024.0 && unit + 1 < UNITS.len() {
        v /= 1024.0;
        unit += 1;
    }
    format!("{v:.1} {}", UNITS[unit])
}

/// A run of message text: prose, or a fenced code block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block<'a> {
    /// Prose between fences.
    Text(&'a str),
    /// A fenced block: its info string (language) and body. An unclosed
    /// fence (still streaming) runs to the end.
    Code {
        /// The info string after the opening fence, trimmed.
        lang: &'a str,
        /// The lines between the fences.
        body: &'a str,
    },
}

/// `text` split into prose and ```` ``` ```` / `~~~` fenced code blocks:
/// the plain-text fallback's only Markdown (following CommonMark fence length,
/// backtick info-string, and ≤3-space indentation rules).
pub fn split_fences(text: &str) -> Vec<Block<'_>> {
    let mut out = Vec::new();
    let mut prose_start = 0;
    let mut pos = 0;
    // (fence char, fence len, info string, body start)
    let mut open: Option<(char, usize, &str, usize)> = None;
    while pos < text.len() {
        let line_end = text[pos..].find('\n').map_or(text.len(), |i| pos + i + 1);
        let line = &text[pos..line_end];
        let indent = line.bytes().take_while(|&b| b == b' ').count();
        let trimmed = if indent <= 3 { &line[indent..] } else { "" };
        match open {
            None if indent <= 3 => {
                if let Some((ch, len, rest)) = parse_fence_run(trimmed)
                    && (ch != '`' || !rest.contains('`'))
                {
                    if prose_start < pos {
                        out.push(Block::Text(&text[prose_start..pos]));
                    }
                    open = Some((ch, len, rest.trim(), line_end));
                }
            }
            Some((ch, open_len, lang, body_start)) if indent <= 3 => {
                if let Some((close_ch, close_len, rest)) = parse_fence_run(trimmed)
                    && close_ch == ch
                    && close_len >= open_len
                    && rest.trim().is_empty()
                {
                    out.push(Block::Code {
                        lang,
                        body: &text[body_start..pos],
                    });
                    open = None;
                    prose_start = line_end;
                }
            }
            _ => {}
        }
        pos = line_end;
    }
    match open {
        Some((_, _, lang, body_start)) => out.push(Block::Code {
            lang,
            body: &text[body_start.min(text.len())..],
        }),
        None if prose_start < text.len() => out.push(Block::Text(&text[prose_start..])),
        None => {}
    }
    out
}

fn parse_fence_run(line: &str) -> Option<(char, usize, &str)> {
    let ch = line.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let len = line.bytes().take_while(|&b| b == ch as u8).count();
    if len < 3 {
        return None;
    }
    Some((ch, len, &line[len..]))
}

// ---------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------

/// A stable entry id. Appended entries count up from 0, prepended
/// (scrollback) entries count down from -1, so ids stay in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryId(pub i64);

/// Who wrote a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The person at the keyboard.
    User,
    /// The agent.
    Assistant,
    /// The system or host (notices, instructions).
    System,
}

impl Role {
    fn label(self) -> &'static str {
        match self {
            Role::User => "You",
            Role::Assistant => "Assistant",
            Role::System => "System",
        }
    }

    fn icon(self) -> Svg {
        Svg::from(match self {
            Role::User => &include_bytes!("../icons/user.svg")[..],
            Role::Assistant => &include_bytes!("../icons/robot-user.svg")[..],
            Role::System => &include_bytes!("../icons/info-circle.svg")[..],
        })
    }
}

/// A button of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAction {
    /// Copy the message's source text.
    Copy,
    /// Reply to the message.
    Reply,
    /// Fork the conversation from the message.
    Fork,
    /// Rewind the conversation to the message.
    Rewind,
}

impl MessageAction {
    fn name(self) -> &'static str {
        match self {
            MessageAction::Copy => "copy",
            MessageAction::Reply => "reply",
            MessageAction::Fork => "fork",
            MessageAction::Rewind => "rewind",
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            MessageAction::Copy => "Copy",
            MessageAction::Reply => "Reply",
            MessageAction::Fork => "Fork from here",
            MessageAction::Rewind => "Rewind to here",
        }
    }

    fn icon(self, copied: bool) -> Svg {
        let bytes: &'static [u8] = match self {
            MessageAction::Copy if copied => include_bytes!("../icons/check.svg"),
            MessageAction::Copy => include_bytes!("../icons/copy.svg"),
            MessageAction::Reply => include_bytes!("../icons/arrow-back-up.svg"),
            MessageAction::Fork => include_bytes!("../icons/git-fork.svg"),
            MessageAction::Rewind => include_bytes!("../icons/history.svg"),
        };
        Svg::from(bytes)
    }
}

/// Which buttons a message offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageActions {
    /// Copy the source text.
    pub copy: bool,
    /// Reply to the message.
    pub reply: bool,
    /// Fork from the message.
    pub fork: bool,
    /// Rewind to the message.
    pub rewind: bool,
}

impl Default for MessageActions {
    // Copy only.
    fn default() -> Self {
        Self { copy: true, reply: false, fork: false, rewind: false }
    }
}

impl MessageActions {
    fn allows(self, action: MessageAction, streaming: bool) -> bool {
        match action {
            MessageAction::Copy => self.copy,
            MessageAction::Reply => self.reply && !streaming,
            MessageAction::Fork => self.fork && !streaming,
            MessageAction::Rewind => self.rewind && !streaming,
        }
    }
}

/// A status marker's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    /// A neutral notice.
    Info,
    /// A run started or is in progress.
    Running,
    /// A run finished.
    Done,
    /// A run was interrupted or cancelled.
    Interrupted,
    /// A run failed.
    Error,
}

impl StatusKind {
    fn tone(self) -> Tone {
        match self {
            StatusKind::Info => Tone::Neutral,
            StatusKind::Running => Tone::Info,
            StatusKind::Done => Tone::Success,
            StatusKind::Interrupted => Tone::Warning,
            StatusKind::Error => Tone::Danger,
        }
    }
}

/// A tool call's progress.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolStatus {
    /// Still running.
    #[default]
    Running,
    /// Finished.
    Ok,
    /// Failed.
    Failed,
    /// Cancelled before it finished.
    Cancelled,
}

impl ToolStatus {
    fn tag(self) -> (&'static str, Tone) {
        match self {
            ToolStatus::Running => ("running", Tone::Info),
            ToolStatus::Ok => ("ok", Tone::Success),
            ToolStatus::Failed => ("failed", Tone::Danger),
            ToolStatus::Cancelled => ("cancelled", Tone::Warning),
        }
    }
}

/// A source a message cites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    /// What the chip shows.
    pub label: SharedString,
    /// Where it points (a path, URL or node key); the host interprets it.
    pub target: SharedString,
}

impl Citation {
    /// A citation of `target`, shown as `label`.
    pub fn new(label: impl Into<SharedString>, target: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            target: target.into(),
        }
    }
}

/// A request for one chunk of an offloaded output: `len` bytes of `blob`
/// from `offset`. The host answers it with
/// [`TranscriptModel::supply_chunk`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkRequest {
    /// The entry whose output it is.
    pub entry: EntryId,
    /// The blob key (a content hash) the output was offloaded to.
    pub blob: SharedString,
    /// First byte wanted.
    pub offset: u64,
    /// Bytes wanted (at most [`CHUNK_BYTES`]).
    pub len: u64,
}

/// A tool call's output: inline text, or a preview of an offloaded blob
/// that loads in chunks when expanded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolOutput {
    preview: String,
    size: u64,
    mime: SharedString,
    blob: Option<SharedString>,
    /// Bytes from offset 0 fetched so far (offloaded outputs only).
    loaded: Vec<u8>,
    /// Populated only when `loaded` contains a genuinely invalid UTF-8 sequence
    /// (not merely a split trailing character), so non-UTF-8 outputs display
    /// replacement characters instead of truncating at the first bad byte.
    loaded_lossy: Option<String>,
    /// The chunk asked for and not yet supplied.
    pending: Option<ChunkRequest>,
    /// Auto-loading pauses after an empty chunk on an incomplete output, so
    /// rendering cannot loop requesting the same offset; "Load more" retries.
    autoload_paused: bool,
    /// Monotonic counter incremented on [`TranscriptModel::release_chunks`],
    /// allowing hosts to ignore stale in-flight chunk replies cleanly.
    generation: u64,
    /// Line starts in `preview`, and in `loaded` (kept as chunks arrive),
    /// so an expanded output renders only its visible lines.
    preview_lines: Vec<usize>,
    loaded_lines: Vec<usize>,
}

/// Byte offsets where the lines of `text` start.
fn line_starts(text: &[u8]) -> Vec<usize> {
    std::iter::once(0)
        .chain(
            text.iter()
                .enumerate()
                .filter(|(_, b)| **b == b'\n')
                .map(|(i, _)| i + 1),
        )
        .collect()
}

impl ToolOutput {
    /// Output small enough to carry whole.
    pub fn inline(text: impl Into<String>) -> Self {
        let preview = text.into();
        Self {
            size: preview.len() as u64,
            preview_lines: line_starts(preview.as_bytes()),
            preview,
            mime: "text/plain".into(),
            blob: None,
            loaded: Vec::new(),
            loaded_lossy: None,
            pending: None,
            autoload_paused: false,
            generation: 0,
            loaded_lines: vec![0],
        }
    }

    /// The text shown expanded and its line starts.
    fn line_view(&self) -> (&str, &[usize]) {
        if self.is_offloaded() {
            let fetched = self
                .loaded_lossy
                .as_deref()
                .unwrap_or_else(|| valid_utf8_prefix(&self.loaded));
            if fetched.len() >= self.preview.len() || self.is_complete() {
                return (fetched, &self.loaded_lines);
            }
        }
        (&self.preview, &self.preview_lines)
    }

    /// Number of lines in [`Self::expanded_text`] (a final line break does
    /// not start another).
    pub fn expanded_line_count(&self) -> usize {
        let (text, starts) = self.line_view();
        let n = starts.partition_point(|&s| s <= text.len());
        if n > 1 && starts[n - 1] == text.len() {
            n - 1
        } else {
            n
        }
    }

    /// Line `ix` of [`Self::expanded_text`], without its line break.
    pub fn expanded_line(&self, ix: usize) -> &str {
        let (text, starts) = self.line_view();
        let Some(&start) = starts.get(ix).filter(|&&s| s <= text.len()) else {
            return "";
        };
        let end = starts
            .get(ix + 1)
            .map_or(text.len(), |&e| e - 1)
            .min(text.len())
            .max(start);
        text[start..end].trim_end_matches('\r')
    }

    /// Output offloaded to `blob`, `size` bytes long, of which `preview` is
    /// the start (cut to [`PREVIEW_BYTES`] on a character boundary).
    pub fn offloaded(
        preview: impl AsRef<str>,
        size: u64,
        mime: impl Into<SharedString>,
        blob: impl Into<SharedString>,
    ) -> Self {
        let preview = preview_cut(preview.as_ref(), PREVIEW_BYTES).to_string();
        Self {
            preview_lines: line_starts(preview.as_bytes()),
            preview,
            size,
            mime: mime.into(),
            blob: Some(blob.into()),
            loaded: Vec::new(),
            loaded_lossy: None,
            pending: None,
            autoload_paused: false,
            generation: 0,
            loaded_lines: vec![0],
        }
    }

    /// Current fetch generation (incremented whenever fetched chunks are
    /// released). Pass this to [`TranscriptModel::supply_chunk_for`] to ignore
    /// stale in-flight replies cleanly.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether scroll-triggered auto-loading is paused (after an empty chunk).
    pub fn is_autoload_paused(&self) -> bool {
        self.autoload_paused
    }

    /// The preview (the whole text for inline output).
    pub fn preview(&self) -> &str {
        &self.preview
    }

    /// Full size, bytes.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// MIME type.
    pub fn mime(&self) -> &SharedString {
        &self.mime
    }

    /// The blob key, for offloaded output.
    pub fn blob(&self) -> Option<&SharedString> {
        self.blob.as_ref()
    }

    /// Whether the output is offloaded (only a preview is carried).
    pub fn is_offloaded(&self) -> bool {
        self.blob.is_some()
    }

    /// Bytes fetched so far: the whole size for inline output.
    pub fn loaded_bytes(&self) -> u64 {
        if self.is_offloaded() {
            self.loaded.len() as u64
        } else {
            self.size
        }
    }

    /// Whether every byte is here.
    pub fn is_complete(&self) -> bool {
        self.loaded_bytes() >= self.size
    }

    /// The raw fetched bytes (offloaded output).
    pub fn loaded(&self) -> &[u8] {
        &self.loaded
    }

    /// The chunk in flight, if any.
    pub fn pending(&self) -> Option<&ChunkRequest> {
        self.pending.as_ref()
    }

    /// The text to show expanded: everything fetched, or the preview while
    /// nothing longer has arrived (and the output is not yet complete).
    pub fn expanded_text(&self) -> &str {
        if !self.is_offloaded() {
            return &self.preview;
        }
        let fetched = self
            .loaded_lossy
            .as_deref()
            .unwrap_or_else(|| valid_utf8_prefix(&self.loaded));
        if fetched.len() >= self.preview.len() || self.is_complete() {
            fetched
        } else {
            &self.preview
        }
    }

    /// The next chunk to fetch, marking it in flight. `None` while one is in
    /// flight, or when the output is inline or complete.
    fn request_next(&mut self, entry: EntryId) -> Option<ChunkRequest> {
        let blob = self.blob.clone()?;
        if self.pending.is_some() || self.is_complete() {
            return None;
        }
        let offset = self.loaded.len() as u64;
        let req = ChunkRequest {
            entry,
            blob,
            offset,
            len: (self.size - offset).min(CHUNK_BYTES as u64),
        };
        self.pending = Some(req.clone());
        Some(req)
    }
}

/// What an entry holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A message.
    Message {
        /// Its author.
        role: Role,
        /// Its text (Markdown), concatenated from deltas byte for byte.
        text: String,
    },
    /// A tool call, folded or expanded.
    ToolCall {
        /// The tool's name.
        name: SharedString,
        /// Its arguments, as text (deltas append here while streaming).
        args: String,
        /// Its output, once there is one.
        output: Option<ToolOutput>,
        /// Folded: its header line only.
        folded: bool,
        /// Progress.
        status: ToolStatus,
    },
    /// Sources cited by the message above.
    Citations(Vec<Citation>),
    /// A status marker (run started, done, interrupted, failed).
    Status {
        /// Its kind.
        kind: StatusKind,
        /// Its label.
        label: SharedString,
    },
}

/// One transcript row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its id.
    pub id: EntryId,
    /// What it holds.
    pub kind: EntryKind,
    /// Still receiving deltas.
    pub streaming: bool,
    /// When it happened, seconds since the Unix epoch, if known.
    pub at: Option<i64>,
    /// The pictures it shows, below its text.
    pub pictures: Vec<Picture>,
}

/// Why a transcript update was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranscriptError {
    /// No entry has that id.
    UnknownEntry(EntryId),
    /// The entry cannot take that update (a delta to a status, say).
    WrongKind(EntryId),
    /// The entry has no offloaded output to fetch.
    NotOffloaded(EntryId),
    /// A chunk arrived out of order: `expected` is the next byte wanted.
    OutOfOrder {
        /// The entry.
        entry: EntryId,
        /// The offset the model expects next.
        expected: u64,
        /// The offset supplied.
        got: u64,
    },
    /// A zero-byte chunk arrived before the offloaded output was complete.
    EmptyChunk {
        /// The entry.
        entry: EntryId,
        /// The offset supplied.
        offset: u64,
    },
}

impl fmt::Display for TranscriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TranscriptError::UnknownEntry(id) => write!(f, "no transcript entry {}", id.0),
            TranscriptError::WrongKind(id) => {
                write!(f, "transcript entry {} cannot take this update", id.0)
            }
            TranscriptError::NotOffloaded(id) => {
                write!(f, "transcript entry {} has no offloaded output", id.0)
            }
            TranscriptError::OutOfOrder {
                entry,
                expected,
                got,
            } => {
                write!(
                    f,
                    "chunk for entry {} at byte {got}, expected byte {expected}",
                    entry.0
                )
            }
            TranscriptError::EmptyChunk { entry, offset } => {
                write!(f, "empty chunk for entry {} at byte {offset}", entry.0)
            }
        }
    }
}

impl std::error::Error for TranscriptError {}

/// The transcript's entries, in display order.
#[derive(Clone, Debug, Default)]
pub struct TranscriptModel {
    entries: std::collections::VecDeque<Entry>,
    /// The id of `entries[0]`.
    first: i64,
}

impl TranscriptModel {
    /// An empty transcript.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry at display index `ix`.
    pub fn get(&self, ix: usize) -> Option<&Entry> {
        self.entries.get(ix)
    }

    /// The entry with `id`.
    pub fn entry(&self, id: EntryId) -> Option<&Entry> {
        self.index_of(id).and_then(|ix| self.entries.get(ix))
    }

    /// All entries, in order.
    pub fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    /// Display index of `id`.
    pub fn index_of(&self, id: EntryId) -> Option<usize> {
        let ix = id.0.checked_sub(self.first)?;
        (ix >= 0 && (ix as usize) < self.entries.len()).then_some(ix as usize)
    }

    fn entry_mut(&mut self, id: EntryId) -> Result<&mut Entry, TranscriptError> {
        let ix = self.index_of(id).ok_or(TranscriptError::UnknownEntry(id))?;
        Ok(&mut self.entries[ix])
    }

    /// Append an entry; returns its id.
    pub fn push(&mut self, kind: EntryKind, streaming: bool) -> EntryId {
        let id = EntryId(self.first + self.entries.len() as i64);
        self.entries.push_back(Entry {
            id,
            kind,
            streaming,
            at: None,
            pictures: Vec::new(),
        });
        id
    }

    /// Insert older entries (scrollback) above the first, keeping their
    /// order; returns their ids.
    pub fn prepend(&mut self, kinds: Vec<EntryKind>) -> Vec<EntryId> {
        let n = kinds.len() as i64;
        let start = self.first - n;
        for (i, kind) in kinds.into_iter().enumerate().rev() {
            self.entries.push_front(Entry {
                id: EntryId(start + i as i64),
                kind,
                streaming: false,
                at: None,
                pictures: Vec::new(),
            });
        }
        self.first = start;
        (0..n).map(|i| EntryId(start + i)).collect()
    }

    /// Append `delta` to a message's text, or a tool call's arguments, byte
    /// for byte. Returns the new length in bytes.
    pub fn append_delta(&mut self, id: EntryId, delta: &str) -> Result<usize, TranscriptError> {
        let entry = self.entry_mut(id)?;
        match &mut entry.kind {
            EntryKind::Message { text, .. } => {
                text.push_str(delta);
                Ok(text.len())
            }
            EntryKind::ToolCall { args, .. } => {
                args.push_str(delta);
                Ok(args.len())
            }
            _ => Err(TranscriptError::WrongKind(id)),
        }
    }

    /// Set when an entry happened, seconds since the Unix epoch.
    pub fn set_time(&mut self, id: EntryId, at: Option<i64>) -> Result<(), TranscriptError> {
        self.entry_mut(id)?.at = at;
        Ok(())
    }

    /// Set the pictures a message or a tool call shows.
    pub fn set_pictures(
        &mut self,
        id: EntryId,
        pictures: Vec<Picture>,
    ) -> Result<(), TranscriptError> {
        let entry = self.entry_mut(id)?;
        if !matches!(entry.kind, EntryKind::Message { .. } | EntryKind::ToolCall { .. }) {
            return Err(TranscriptError::WrongKind(id));
        }
        entry.pictures = pictures;
        Ok(())
    }

    /// Mark an entry as no longer streaming.
    pub fn finish(&mut self, id: EntryId) -> Result<(), TranscriptError> {
        self.entry_mut(id)?.streaming = false;
        Ok(())
    }

    /// Set a tool call's output and status.
    pub fn set_tool_output(
        &mut self,
        id: EntryId,
        new_output: Option<ToolOutput>,
        new_status: ToolStatus,
    ) -> Result<(), TranscriptError> {
        match &mut self.entry_mut(id)?.kind {
            EntryKind::ToolCall { output, status, .. } => {
                *output = new_output;
                *status = new_status;
                Ok(())
            }
            _ => Err(TranscriptError::WrongKind(id)),
        }
    }

    /// Fold or expand a tool call. Expanding an offloaded output that is
    /// not complete returns the first chunk to fetch.
    pub fn set_folded(
        &mut self,
        id: EntryId,
        fold: bool,
    ) -> Result<Option<ChunkRequest>, TranscriptError> {
        match &mut self.entry_mut(id)?.kind {
            EntryKind::ToolCall { folded, output, .. } => {
                *folded = fold;
                Ok(if fold {
                    None
                } else {
                    output.as_mut().and_then(|o| o.request_next(id))
                })
            }
            _ => Err(TranscriptError::WrongKind(id)),
        }
    }

    /// Flip a tool call's fold; see [`Self::set_folded`].
    pub fn toggle_fold(&mut self, id: EntryId) -> Result<Option<ChunkRequest>, TranscriptError> {
        let folded = match &self
            .entry(id)
            .ok_or(TranscriptError::UnknownEntry(id))?
            .kind
        {
            EntryKind::ToolCall { folded, .. } => *folded,
            _ => return Err(TranscriptError::WrongKind(id)),
        };
        self.set_folded(id, !folded)
    }

    /// Whether a tool call is folded (`None` for other entries).
    pub fn is_folded(&self, id: EntryId) -> Option<bool> {
        match &self.entry(id)?.kind {
            EntryKind::ToolCall { folded, .. } => Some(*folded),
            _ => None,
        }
    }

    /// The next chunk of an expanded, offloaded output ("load more").
    pub fn next_chunk(&mut self, id: EntryId) -> Result<Option<ChunkRequest>, TranscriptError> {
        match &mut self.entry_mut(id)?.kind {
            EntryKind::ToolCall {
                output: Some(o), ..
            } if o.is_offloaded() => Ok(o.request_next(id)),
            EntryKind::ToolCall { .. } => Err(TranscriptError::NotOffloaded(id)),
            _ => Err(TranscriptError::WrongKind(id)),
        }
    }

    /// Supply bytes of an offloaded output from `offset`. Chunks join in
    /// order, byte-exact; bytes past the output's size are dropped. Returns
    /// whether the output is now complete.
    pub fn supply_chunk(
        &mut self,
        id: EntryId,
        offset: u64,
        bytes: &[u8],
    ) -> Result<bool, TranscriptError> {
        match &mut self.entry_mut(id)?.kind {
            EntryKind::ToolCall {
                output: Some(o), ..
            } if o.is_offloaded() => {
                let expected = o.loaded.len() as u64;
                if offset != expected {
                    return Err(TranscriptError::OutOfOrder {
                        entry: id,
                        expected,
                        got: offset,
                    });
                }
                let room = usize::try_from(o.size - expected).unwrap_or(usize::MAX);
                if room > 0 && bytes.is_empty() {
                    if o.pending.as_ref().is_some_and(|p| p.offset == offset) {
                        o.pending = None;
                    }
                    o.autoload_paused = true;
                    return Err(TranscriptError::EmptyChunk { entry: id, offset });
                }
                let start = o.loaded.len();
                o.loaded.extend_from_slice(&bytes[..bytes.len().min(room)]);
                o.autoload_paused = false;
                match std::str::from_utf8(&o.loaded) {
                    Err(e) if e.error_len().is_some() => {
                        let lossy = String::from_utf8_lossy(&o.loaded).into_owned();
                        o.loaded_lines = line_starts(lossy.as_bytes());
                        o.loaded_lossy = Some(lossy);
                    }
                    _ => {
                        if o.loaded_lossy.take().is_some() {
                            o.loaded_lines = line_starts(&o.loaded);
                        } else {
                            let new_lines = o.loaded[start..]
                                .iter()
                                .enumerate()
                                .filter(|(_, b)| **b == b'\n');
                            o.loaded_lines.extend(new_lines.map(|(i, _)| start + i + 1));
                        }
                    }
                }
                if o.pending.as_ref().is_some_and(|p| p.offset == offset) {
                    o.pending = None;
                }
                Ok(o.is_complete())
            }
            EntryKind::ToolCall { .. } => Err(TranscriptError::NotOffloaded(id)),
            _ => Err(TranscriptError::WrongKind(id)),
        }
    }

    /// Supply bytes of an offloaded output from `offset`, ignoring stale
    /// replies whose `generation` no longer matches
    /// [`ToolOutput::generation`] (e.g. after [`Self::release_chunks`]).
    pub fn supply_chunk_for(
        &mut self,
        id: EntryId,
        generation: u64,
        offset: u64,
        bytes: &[u8],
    ) -> Result<bool, TranscriptError> {
        if let Some(Entry {
            kind: EntryKind::ToolCall {
                output: Some(o), ..
            },
            ..
        }) = self.entry(id)
            && o.is_offloaded()
            && generation != o.generation
        {
            return Ok(false);
        }
        self.supply_chunk(id, offset, bytes)
    }

    /// Forget a chunk request that failed, so it can be asked again.
    pub fn cancel_chunk(&mut self, id: EntryId) -> Result<(), TranscriptError> {
        if let EntryKind::ToolCall {
            output: Some(o), ..
        } = &mut self.entry_mut(id)?.kind
        {
            o.pending = None;
        }
        Ok(())
    }

    /// Drop an offloaded output's fetched bytes (keeping its preview) and
    /// fold it: a host calls this for rows scrolled far away (eviction is
    /// host-managed; there is no automatic per-hash cache or scroll-distance
    /// eviction inside the view). Increments [`ToolOutput::generation`] and
    /// returns the bytes freed.
    pub fn release_chunks(&mut self, id: EntryId) -> Result<usize, TranscriptError> {
        match &mut self.entry_mut(id)?.kind {
            EntryKind::ToolCall {
                output: Some(o),
                folded,
                ..
            } if o.is_offloaded() => {
                let freed = o.loaded.len();
                o.loaded = Vec::new();
                o.loaded_lossy = None;
                o.loaded_lines = vec![0];
                o.pending = None;
                o.autoload_paused = false;
                o.generation = o.generation.wrapping_add(1);
                *folded = true;
                Ok(freed)
            }
            _ => Ok(0),
        }
    }

    /// Remove every entry.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.first = 0;
    }
}

// ---------------------------------------------------------------------------
// View
// ---------------------------------------------------------------------------

/// What a [`TranscriptView`] tells its host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranscriptEvent {
    /// Fetch this chunk of an offloaded output and pass it to
    /// [`TranscriptView::supply_chunk`].
    FetchChunk(ChunkRequest),
    /// A tool call was folded (`true`) or expanded.
    FoldChanged {
        /// The tool call.
        entry: EntryId,
        /// Its new fold.
        folded: bool,
    },
    /// A picture is on screen: fetch its bytes and pass them to
    /// [`TranscriptView::supply_picture`], or say why not with
    /// [`TranscriptView::fail_picture`].
    FetchPicture(Picture),
    /// The person wants a picture as a file.
    SavePicture {
        /// The picture.
        picture: Picture,
        /// Its bytes, as they came.
        bytes: std::sync::Arc<Vec<u8>>,
    },
    /// The oldest entries shown are in reach, and [`TranscriptView::set_older`]
    /// said there are more: put them above with
    /// [`TranscriptView::prepend_history`]. Asked once; `set_older` arms it
    /// again.
    OlderWanted,
    /// A button of a message was pressed.
    Message {
        /// The message.
        entry: EntryId,
        /// The action pressed.
        action: MessageAction,
    },
    /// A branch's line was clicked.
    BranchClicked(SharedString),
    /// A citation chip was clicked.
    CitationClicked {
        /// The citations entry.
        entry: EntryId,
        /// The citation clicked.
        citation: Citation,
    },
}

type FetchHook = Rc<dyn Fn(&ChunkRequest, &mut App)>;
type ActionSpec = (MessageAction, ElementId, FocusHandle);

/// Overdraw above and below the viewport, px.
const OVERDRAW: f32 = 400.0;
/// How far a message stays clear of the other side's edge, px: yours of the
/// left one, everybody else's of the right one.
const SIDE_GAP: f32 = 28.0;
/// A message's author icon and a finished tool call's check mark, px.
const ICON: f32 = 14.0;
/// Height an expanded output's own scroll area grows to, px.
const EXPANDED_MAX_H: f32 = 360.0;
/// Lines from an expanded output's end at which the next chunk loads.
const AUTOLOAD_LINES: usize = 64;
/// Entries from the first at which the ones before it are asked for.
const OLDER_AHEAD: usize = 4;
/// Side of a message action button at font scale 1, px.
const ACTION_BUTTON: f32 = 16.0;
/// Space between message action buttons at font scale 1, px.
const ACTION_GAP: f32 = 2.0;
/// How long Copy shows a check mark, ms.
const COPY_FEEDBACK_MS: u64 = 1500;

/// The append-only transcript view. See the module docs.
pub struct TranscriptView {
    id: ElementId,
    pub(super) model: TranscriptModel,
    pub(super) pictures: Pictures,
    list: ListState,
    focus: FocusHandle,
    markdown: bool,
    actions: MessageActions,
    branches: Vec<BranchLine>,
    hovered_message: Option<EntryId>,
    branch_hover: Option<(EntryId, usize)>,
    copied: Option<(EntryId, std::time::Instant)>,
    /// There are older entries nobody was asked for yet.
    older: bool,
    on_fetch: Option<FetchHook>,
    #[cfg(feature = "markdown")]
    pub(super) rendered: std::collections::HashMap<EntryId, lace_markdown_gpui::ChatMarkdown>,
}

impl EventEmitter<TranscriptEvent> for TranscriptView {}

impl Focusable for TranscriptView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TranscriptView {
    /// An empty transcript that follows its tail.
    pub fn new(id: impl Into<ElementId>, cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(OVERDRAW));
        list.set_follow_mode(FollowMode::Tail);
        Self {
            id: id.into(),
            model: TranscriptModel::new(),
            pictures: Pictures::default(),
            list,
            focus: cx.focus_handle(),
            markdown: cfg!(feature = "markdown"),
            actions: MessageActions::default(),
            branches: Vec::new(),
            hovered_message: None,
            branch_hover: None,
            copied: None,
            older: false,
            on_fetch: None,
            #[cfg(feature = "markdown")]
            rendered: Default::default(),
        }
    }

    /// Render message bodies as Markdown (`markdown` feature; default on
    /// when it is enabled). Off, or without the feature, they render as
    /// plain text with fenced code blocks.
    pub fn markdown(mut self, on: bool) -> Self {
        self.markdown = on && cfg!(feature = "markdown");
        self
    }

    /// Also call `f` for every chunk request (besides emitting
    /// [`TranscriptEvent::FetchChunk`]), including programmatic
    /// [`Self::set_folded`] calls.
    pub fn on_fetch(mut self, f: impl Fn(&ChunkRequest, &mut App) + 'static) -> Self {
        self.on_fetch = Some(Rc::new(f));
        self
    }

    /// The model.
    pub fn model(&self) -> &TranscriptModel {
        &self.model
    }

    /// The list state (scroll position, follow mode).
    pub fn list_state(&self) -> &ListState {
        &self.list
    }

    /// Set which buttons the messages offer.
    pub fn set_actions(&mut self, actions: MessageActions, cx: &mut Context<Self>) {
        if self.actions != actions {
            self.actions = actions;
            cx.notify();
        }
    }

    /// Set the branch lines shown at the left of the entries.
    pub fn set_branches(&mut self, branches: Vec<BranchLine>, cx: &mut Context<Self>) {
        if self.branches != branches {
            self.branches = branches;
            self.branch_hover = None;
            self.list.remeasure_items(0..self.model.len());
            cx.notify();
        }
    }

    /// The branch lines, in the order the host gave them.
    pub fn branches(&self) -> &[BranchLine] {
        &self.branches
    }

    /// Whether message bodies render as Markdown.
    pub fn is_markdown(&self) -> bool {
        self.markdown
    }

    fn appended(&mut self, cx: &mut Context<Self>) {
        let n = self.model.len();
        self.list.splice(n - 1..n - 1, 1);
        cx.notify();
    }

    pub(super) fn changed(&mut self, id: EntryId, cx: &mut Context<Self>) {
        if let Some(ix) = self.model.index_of(id) {
            self.list.remeasure_items(ix..ix + 1);
        }
        cx.notify();
    }

    /// Append a message; `text` may be empty for an assistant message about
    /// to stream.
    pub fn push_message(
        &mut self,
        role: Role,
        text: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> EntryId {
        let text = text.into();
        let streaming = role == Role::Assistant && text.is_empty();
        let id = self.model.push(
            EntryKind::Message {
                role,
                text: text.clone(),
            },
            streaming,
        );
        self.sync_markdown(id, &text, cx);
        self.appended(cx);
        id
    }

    /// Append a (running, folded) tool call.
    pub fn push_tool_call(
        &mut self,
        name: impl Into<SharedString>,
        args: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> EntryId {
        let kind = EntryKind::ToolCall {
            name: name.into(),
            args: args.into(),
            output: None,
            folded: true,
            status: ToolStatus::Running,
        };
        let id = self.model.push(kind, false);
        self.appended(cx);
        id
    }

    /// Append citation chips.
    pub fn push_citations(&mut self, citations: Vec<Citation>, cx: &mut Context<Self>) -> EntryId {
        let id = self.model.push(EntryKind::Citations(citations), false);
        self.appended(cx);
        id
    }

    /// Append a status marker.
    pub fn push_status(
        &mut self,
        kind: StatusKind,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> EntryId {
        let id = self.model.push(
            EntryKind::Status {
                kind,
                label: label.into(),
            },
            false,
        );
        self.appended(cx);
        id
    }

    /// Insert older entries above the first (a `history.page`), keeping
    /// the scroll position on what was showing.
    pub fn prepend_history(
        &mut self,
        kinds: Vec<EntryKind>,
        cx: &mut Context<Self>,
    ) -> Vec<EntryId> {
        if kinds.is_empty() {
            return Vec::new();
        }
        let ids = self.model.prepend(kinds);
        #[cfg(feature = "markdown")]
        if self.markdown {
            for id in &ids {
                let text = match self.model.entry(*id).map(|e| &e.kind) {
                    Some(EntryKind::Message { text, .. }) => Some(text.clone()),
                    _ => None,
                };
                if let Some(text) = text {
                    self.sync_markdown(*id, &text, cx);
                }
            }
        }
        self.list.splice(0..0, ids.len());
        cx.notify();
        ids
    }

    /// Whether there are entries older than the first. While there are, the
    /// view emits [`TranscriptEvent::OlderWanted`] as soon as the first ones
    /// come near, or when the entries do not fill the view.
    pub fn set_older(&mut self, more: bool, cx: &mut Context<Self>) {
        if self.older != more {
            self.older = more;
            cx.notify();
        }
    }

    /// Whether the entries are taller than their viewport.
    fn has_overflow(list: &ListState) -> bool {
        f32::from(list.max_offset_for_scrollbar().y) > 0.5
    }

    /// Whether the first entries are on screen or nearly so.
    fn near_first(list: &ListState) -> bool {
        let Some(last) = list.item_count().checked_sub(1) else {
            return true;
        };
        list.item_is_above_viewport(last.min(OLDER_AHEAD)) == Some(false)
    }

    /// Append a streamed delta to a message (or a tool call's arguments),
    /// byte for byte, re-measuring only that row.
    pub fn append_delta(
        &mut self,
        id: EntryId,
        delta: &str,
        cx: &mut Context<Self>,
    ) -> Result<usize, TranscriptError> {
        let len = self.model.append_delta(id, delta)?;
        #[cfg(feature = "markdown")]
        if self.markdown {
            if let Some(md) = self.rendered.get_mut(&id) {
                md.push_delta(delta, cx);
            } else {
                let text = match self.model.entry(id).map(|e| &e.kind) {
                    Some(EntryKind::Message { text, .. }) => Some(text.clone()),
                    _ => None,
                };
                if let Some(text) = text {
                    self.sync_markdown(id, &text, cx);
                }
            }
        }
        if let Ok(e) = self.model.entry_mut(id)
            && matches!(e.kind, EntryKind::Message { .. })
        {
            e.streaming = true;
        }
        self.changed(id, cx);
        Ok(len)
    }

    /// Mark an entry as done streaming.
    pub fn finish(&mut self, id: EntryId, cx: &mut Context<Self>) -> Result<(), TranscriptError> {
        self.model.finish(id)?;
        self.changed(id, cx);
        Ok(())
    }

    /// Set a tool call's output and status.
    pub fn set_tool_output(
        &mut self,
        id: EntryId,
        output: ToolOutput,
        status: ToolStatus,
        cx: &mut Context<Self>,
    ) -> Result<(), TranscriptError> {
        self.model.set_tool_output(id, Some(output), status)?;
        self.changed(id, cx);
        Ok(())
    }

    /// Set when an entry happened, seconds since the Unix epoch. Messages and
    /// tool calls show it.
    pub fn set_time(
        &mut self,
        id: EntryId,
        at: Option<i64>,
        cx: &mut Context<Self>,
    ) -> Result<(), TranscriptError> {
        self.model.set_time(id, at)?;
        self.changed(id, cx);
        Ok(())
    }

    /// Set a tool call's status, keeping its output.
    pub fn set_tool_status(
        &mut self,
        id: EntryId,
        status: ToolStatus,
        cx: &mut Context<Self>,
    ) -> Result<(), TranscriptError> {
        let output = match &self
            .model
            .entry(id)
            .ok_or(TranscriptError::UnknownEntry(id))?
            .kind
        {
            EntryKind::ToolCall { output, .. } => output.clone(),
            _ => return Err(TranscriptError::WrongKind(id)),
        };
        self.model.set_tool_output(id, output, status)?;
        self.changed(id, cx);
        Ok(())
    }

    fn is_chunk_pending(&self, req: &ChunkRequest) -> bool {
        self.model.entry(req.entry).is_some_and(|entry| {
            matches!(
                &entry.kind,
                EntryKind::ToolCall {
                    output: Some(o),
                    ..
                } if o.pending() == Some(req)
            )
        })
    }

    fn request(
        &mut self,
        req: Option<ChunkRequest>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(req) = req else { return };
        let on_fetch = self.on_fetch.clone();
        let entity = cx.entity().downgrade();
        // Always defer chunk dispatch outside the current `&mut TranscriptView`
        // borrow (especially during `render_output_lines`) so a synchronous
        // `on_fetch` cache hit can call `supply_chunk` without double-borrowing.
        match window {
            Some(window) => {
                window.defer(cx, move |_, cx| {
                    let Some(e) = entity.upgrade() else { return };
                    let should_fetch = e.update(cx, |t, cx| {
                        if !t.is_chunk_pending(&req) {
                            return false;
                        }
                        cx.emit(TranscriptEvent::FetchChunk(req.clone()));
                        cx.notify();
                        true
                    });
                    if should_fetch && let Some(f) = on_fetch {
                        f(&req, cx);
                    }
                });
            }
            None => {
                cx.defer(move |cx| {
                    let Some(e) = entity.upgrade() else { return };
                    let should_fetch = e.update(cx, |t, cx| {
                        if !t.is_chunk_pending(&req) {
                            return false;
                        }
                        cx.emit(TranscriptEvent::FetchChunk(req.clone()));
                        cx.notify();
                        true
                    });
                    if should_fetch && let Some(f) = on_fetch {
                        f(&req, cx);
                    }
                });
            }
        }
    }

    /// Fold or expand a tool call (expanding an offloaded output requests
    /// its first chunk).
    pub fn set_folded(
        &mut self,
        id: EntryId,
        folded: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), TranscriptError> {
        let req = self.model.set_folded(id, folded)?;
        cx.emit(TranscriptEvent::FoldChanged { entry: id, folded });
        self.request(req, None, cx);
        self.changed(id, cx);
        Ok(())
    }

    fn toggle(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(req) = self.model.toggle_fold(id) else {
            return;
        };
        let folded = self.model.is_folded(id).unwrap_or(true);
        cx.emit(TranscriptEvent::FoldChanged { entry: id, folded });
        self.request(req, Some(window), cx);
        self.changed(id, cx);
    }

    fn load_more(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(req) = self.model.next_chunk(id) {
            if let Ok(entry) = self.model.entry_mut(id)
                && let EntryKind::ToolCall {
                    output: Some(o), ..
                } = &mut entry.kind
            {
                o.autoload_paused = false;
            }
            self.request(req, Some(window), cx);
            self.changed(id, cx);
        }
    }

    /// The visible lines of an expanded output; nearing the end of what is
    /// loaded asks for the next chunk (deferred outside render).
    fn render_output_lines(
        &mut self,
        id: EntryId,
        range: std::ops::Range<usize>,
        line_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(Entry {
            kind: EntryKind::ToolCall {
                output: Some(o), ..
            },
            ..
        }) = self.model.entry(id)
        else {
            return Vec::new();
        };
        let near_end = range.end + AUTOLOAD_LINES >= o.expanded_line_count();
        let rows = range
            .map(|i| {
                let line = o.expanded_line(i);
                let text = if line.is_empty() {
                    SharedString::default()
                } else {
                    SharedString::from(line.to_string())
                };
                div()
                    .h(px(line_h))
                    .w_full()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(text)
                    .into_any_element()
            })
            .collect();
        let wants_more =
            o.is_offloaded() && !o.is_complete() && o.pending().is_none() && !o.autoload_paused;
        if near_end
            && wants_more
            && let Ok(req) = self.model.next_chunk(id)
        {
            self.request(req, Some(window), cx);
        }
        rows
    }

    /// Supply a fetched chunk of an offloaded output (see
    /// [`TranscriptModel::supply_chunk`]). Returns whether it is complete.
    pub fn supply_chunk(
        &mut self,
        id: EntryId,
        offset: u64,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) -> Result<bool, TranscriptError> {
        let done = self.model.supply_chunk(id, offset, bytes)?;
        self.changed(id, cx);
        Ok(done)
    }

    /// Supply a fetched chunk of an offloaded output, ignoring stale replies
    /// whose `generation` no longer matches [`ToolOutput::generation`].
    pub fn supply_chunk_for(
        &mut self,
        id: EntryId,
        generation: u64,
        offset: u64,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) -> Result<bool, TranscriptError> {
        let done = self.model.supply_chunk_for(id, generation, offset, bytes)?;
        self.changed(id, cx);
        Ok(done)
    }

    /// Forget a failed chunk request, so "load more" can ask again.
    pub fn cancel_chunk(
        &mut self,
        id: EntryId,
        cx: &mut Context<Self>,
    ) -> Result<(), TranscriptError> {
        self.model.cancel_chunk(id)?;
        self.changed(id, cx);
        Ok(())
    }

    /// Drop an offloaded output's fetched bytes and fold it. Chunk caching and
    /// scroll-distance eviction are host-managed: this increments
    /// [`ToolOutput::generation`] so stale in-flight replies supplied via
    /// [`Self::supply_chunk_for`] are ignored cleanly.
    pub fn release_chunks(
        &mut self,
        id: EntryId,
        cx: &mut Context<Self>,
    ) -> Result<usize, TranscriptError> {
        let freed = self.model.release_chunks(id)?;
        self.changed(id, cx);
        Ok(freed)
    }

    /// Remove every entry.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.model.clear();
        self.pictures.clear();
        self.branches.clear();
        self.hovered_message = None;
        self.branch_hover = None;
        self.copied = None;
        #[cfg(feature = "markdown")]
        self.rendered.clear();
        self.list.reset(0);
        // What comes next is read from its end, wherever this was left.
        self.list.set_follow_mode(FollowMode::Tail);
        self.older = false;
        cx.notify();
    }

    /// Scroll to the newest entry and follow the tail again.
    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.list.scroll_to_end();
        self.list.set_follow_mode(FollowMode::Tail);
        cx.notify();
    }

    #[cfg(feature = "markdown")]
    fn sync_markdown(&mut self, id: EntryId, text: &str, cx: &mut Context<Self>) {
        if !self.markdown {
            return;
        }
        let md = self.rendered.entry(id).or_default();
        md.set_markdown_source(text, cx);
    }

    #[cfg(not(feature = "markdown"))]
    fn sync_markdown(&mut self, _: EntryId, _: &str, _: &mut Context<Self>) {}

    /// The actions a message offers, with stable ids and focus handles.
    fn action_specs(
        &self,
        entry: &Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<ActionSpec> {
        if matches!(entry.kind, EntryKind::Message { role: Role::System, .. }) {
            return Vec::new();
        }
        [
            MessageAction::Copy,
            MessageAction::Reply,
            MessageAction::Fork,
            MessageAction::Rewind,
        ]
        .into_iter()
        .filter(|action| self.actions.allows(*action, entry.streaming))
        .map(|action| {
            let base = entry_element_id("transcript-message-action", entry.id);
            let id = child_id(&base, action.name());
            let focus = window.use_keyed_state(child_id(&id, "focus"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            });
            let focus = focus.read(cx).clone();
            (action, id, focus)
        })
        .collect()
    }

    /// Do a message action and tell the host.
    fn message_action(
        &mut self,
        entry: EntryId,
        action: MessageAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(found) = self.model.entry(entry) else {
            return;
        };
        let EntryKind::Message { role, text } = &found.kind else {
            return;
        };
        if *role == Role::System || !self.actions.allows(action, found.streaming) {
            return;
        }
        let source = text.clone();
        if action == MessageAction::Copy {
            cx.write_to_clipboard(ClipboardItem::new_string(source));
            let now = std::time::Instant::now();
            self.copied = Some((entry, now));
            let view = cx.entity().downgrade();
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(COPY_FEEDBACK_MS))
                        .await;
                    cx.update(|_, cx| {
                        let _ = view.update(cx, |t, cx| {
                            if t.copied == Some((entry, now)) {
                                t.copied = None;
                                cx.notify();
                            }
                        });
                    })
                    .ok();
                })
                .detach();
        }
        cx.emit(TranscriptEvent::Message { entry, action });
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn action_button(
        entry: EntryId,
        action: MessageAction,
        id: ElementId,
        focus: FocusHandle,
        show: bool,
        copied: bool,
        style: &LaceStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ix = Interaction::new(id.clone(), window, cx).with_focus(focus.clone());
        let face = rules::button_face(style, ix.state(window, cx), ButtonKind::Flat);
        let visible = show || focus.is_focused(window);
        let side = if visible { ACTION_BUTTON * style.font_scale } else { 0.0 };
        let selector = format!("transcript-action-{}-{}", entry.0, action.name());
        let tooltip = action.tooltip();
        let view = cx.entity().downgrade();
        let activate = Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |t, cx| t.message_action(entry, action, window, cx));
        });
        let click = activate.clone();
        let button = div()
            .id(id)
            .debug_selector(move || selector)
            .role(AccessRole::Button)
            .aria_label(tooltip)
            .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
            .w(px(side))
            .h(px(side))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .opacity(if visible { 1.0 } else { 0.0 })
            .child(icons::icon(action.icon(copied), 12.0)(hsla(face.text)));
        let button = apply_face(button, &face, style, style.control_radius);
        let button = ix.bind(button, false);
        button
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                click(window, cx);
            })
            .on_key_down(move |ev, window, cx| {
                if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    activate(window, cx);
                }
            })
            .into_any_element()
    }

    fn render_entry(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entry) = self.model.get(ix).cloned() else {
            return div().into_any_element();
        };
        let style = cx.lace().clone();
        let mono = cx.theme().mono_font_family.clone();
        let branch_row = branches::row(&self.branches, &self.model, ix);
        let folded = matches!(entry.kind, EntryKind::ToolCall { folded: true, .. });
        let pictures = if folded { None } else { self.render_pictures(&entry, &style, cx) };
        let body: AnyElement = match &entry.kind {
            EntryKind::Message { role, text } => {
                self.render_message(&entry, *role, text, pictures, &style, &mono, window, cx)
            }
            EntryKind::ToolCall {
                name,
                args,
                output,
                folded,
                status,
            } => self.render_tool(
                &entry,
                pictures,
                name,
                args,
                output.as_ref(),
                *folded,
                *status,
                &style,
                &mono,
                cx,
            ),
            EntryKind::Citations(items) => self.render_citations(entry.id, items, &style, cx),
            EntryKind::Status { kind, label } => render_status(entry.id, *kind, label, &style),
        };
        let Some(branch_row) = branch_row else {
            return div().w_full().px(px(10.)).py(px(4.)).child(body).into_any_element();
        };
        let view = cx.entity().downgrade();
        let hover_view = view.clone();
        let on_hover: branches::HoverHook = Rc::new(move |lane, over, cx| {
            let _ = hover_view.update(cx, |t, cx| {
                if over {
                    t.branch_hover = Some((entry.id, lane));
                } else if t.branch_hover == Some((entry.id, lane)) {
                    t.branch_hover = None;
                }
                cx.notify();
            });
        });
        let on_click: branches::ClickHook = Rc::new(move |id, cx| {
            let _ = view.update(cx, |_, cx| cx.emit(TranscriptEvent::BranchClicked(id)));
        });
        let hovered = self
            .branch_hover
            .and_then(|(id, lane)| (id == entry.id).then_some(lane));
        let gutter = branches::gutter(entry.id, branch_row, hovered, &style, on_hover, on_click);
        div()
            .w_full()
            .px(px(10.))
            .flex()
            .child(gutter)
            .child(div().flex_1().min_w_0().py(px(4.)).child(body))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_message(
        &self,
        entry: &Entry,
        role: Role,
        text: &str,
        pictures: Option<AnyElement>,
        style: &LaceStyle,
        mono: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "markdown")]
        let body = match self.rendered.get(&entry.id).filter(|_| self.markdown) {
            Some(md) => md.render(cx),
            None => plain_body(text, style, mono),
        };
        #[cfg(not(feature = "markdown"))]
        let body = {
            let _ = &cx;
            plain_body(text, style, mono)
        };
        let label = if entry.streaming {
            format!("{} …", role.label())
        } else {
            role.label().to_string()
        };
        let (fill, edge, mark, ink) = message_colors(role, style);
        let entry_id = entry.id;
        let specs = self.action_specs(entry, window, cx);
        let actions_focused = specs.iter().any(|(_, _, focus)| focus.is_focused(window));
        let show_actions = self.hovered_message == Some(entry_id) || actions_focused;
        let scale = style.font_scale;
        let actions_width = if specs.is_empty() {
            0.0
        } else {
            (specs.len() as f32 * ACTION_BUTTON + (specs.len() - 1) as f32 * ACTION_GAP + 6.0)
                * scale
        };
        let copied = self.copied.is_some_and(|(id, at)| {
            id == entry_id && at.elapsed().as_millis() < u128::from(COPY_FEEDBACK_MS)
        });
        let view = cx.entity().downgrade();
        let bubble = div()
            .id(entry_element_id("transcript-message", entry_id))
            .debug_selector(move || format!("transcript-message-{}", entry_id.0))
            .role(AccessRole::Article)
            .aria_label(SharedString::from(format!("{} message", role.label())))
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(style.frame_radius))
            .border_1()
            .border_color(hsla(edge))
            .bg(hsla(fill))
            .when(role != Role::System, |d| {
                d.on_hover(move |over, _, cx| {
                    let _ = view.update(cx, |t, cx| {
                        if *over {
                            t.hovered_message = Some(entry_id);
                        } else if t.hovered_message == Some(entry_id) {
                            t.hovered_message = None;
                        }
                        cx.notify();
                    });
                })
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .text_size(px(style.small_font_size))
                    .child(
                        div()
                            .flex_none()
                            .mr(px(6.))
                            .child(icons::icon(role.icon(), ICON)(hsla(mark))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hsla(ink))
                            .when(show_actions && !specs.is_empty(), |d| {
                                d.pr(px(actions_width))
                            })
                            .child(label),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .flex()
                            .items_center()
                            .min_h(px(style.small_font_size * 1.5))
                            .children(entry.at.map(|at| {
                                div().ml(px(6.)).child(time_label(at, style)).into_any_element()
                            }))
                            .children((!specs.is_empty()).then(|| {
                                div()
                                    .absolute()
                                    .right_full()
                                    .top_0()
                                    .bottom_0()
                                    .my_auto()
                                    .mr(px(6.0 * scale))
                                    .flex()
                                    .items_center()
                                    .gap(px(ACTION_GAP * scale))
                                    .children(specs.iter().map(|(action, id, focus)| {
                                        Self::action_button(
                                            entry_id,
                                            *action,
                                            id.clone(),
                                            focus.clone(),
                                            show_actions,
                                            copied,
                                            style,
                                            window,
                                            cx,
                                        )
                                    }))
                                    .into_any_element()
                            })),
                    ),
            )
            .when(!text.is_empty() || pictures.is_none(), |d| {
                d.child(
                    div()
                        .text_size(px(style.font_size))
                        .text_color(hsla(ink))
                        .child(body),
                )
            })
            .children(pictures);
        div()
            .w_full()
            .map(|d| match role {
                Role::User => d.pl(px(SIDE_GAP)),
                Role::Assistant => d.pr(px(SIDE_GAP)),
                Role::System => d,
            })
            .child(bubble)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tool(
        &self,
        entry: &Entry,
        pictures: Option<AnyElement>,
        name: &SharedString,
        args: &str,
        output: Option<&ToolOutput>,
        folded: bool,
        status: ToolStatus,
        style: &LaceStyle,
        mono: &SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, at) = (entry.id, entry.at);
        let p = &style.active;
        let line = hsla(paint::mix(p.window, p.text, 0.18));
        let glyph_color = hsla(p.placeholder);
        let (status_label, tone) = status.tag();
        // What came back: pictures by their number, text by its size.
        let size = match entry.pictures.len() {
            0 => output.map(|o| format_bytes(o.size())),
            1 => Some("1 picture".to_string()),
            n => Some(format!("{n} pictures")),
        };
        let header = div()
            .id(entry_element_id("transcript-tool-header", id))
            .role(AccessRole::Button)
            .aria_label(SharedString::from(format!(
                "Tool call {name}, {status_label}, {}",
                if folded { "folded" } else { "expanded" }
            )))
            .aria_expanded(!folded)
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(style.control_height))
            .px(px(6.))
            .cursor_pointer()
            .debug_selector(move || format!("transcript-tool-{}", id.0))
            .child(
                div()
                    .w(px(12.))
                    .h(px(12.))
                    .child(glyph::painter(move |b, window, _| {
                        glyph::paint_chevron(
                            window,
                            b,
                            if folded { Dir::Right } else { Dir::Down },
                            glyph_color,
                            7.0,
                        )
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(relative(0.6))
                    .truncate()
                    .font_family(mono.clone())
                    .text_color(hsla(p.text))
                    .child(name.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(hsla(p.placeholder))
                    .child({
                        let first = first_line(args);
                        if first.is_empty() {
                            SharedString::default()
                        } else {
                            SharedString::from(first.to_string())
                        }
                    }),
            )
            .when_some(size, |d, s| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(style.small_font_size))
                        .text_color(hsla(p.placeholder))
                        .child(s),
                )
            })
            // How it went: a check mark when all is well, words when it is not.
            .child(match status {
                ToolStatus::Ok => icons::icon(
                    Svg::from(&include_bytes!("../icons/check.svg")[..]),
                    ICON,
                )(hsla(paint::ensure(style.status.success, p.window, 3.0))),
                _ => Tag::new(status_label).tone(tone).into_any_element(),
            })
            .children(at.map(|at| time_label(at, style)))
            .on_click(cx.listener(move |this, _, window, cx| this.toggle(id, window, cx)));

        let mono_box_base = || {
            div()
                .w_full()
                .px(px(8.))
                .py(px(6.))
                .font_family(mono.clone())
                .text_size(px(style.small_font_size))
                .text_color(hsla(p.text))
                .bg(hsla(p.base))
                .rounded(px(style.control_radius))
        };
        let mono_box = |text: SharedString| mono_box_base().child(text);

        let body: Option<AnyElement> = output.filter(|_| !folded).map(|o| {
            let more = o.is_offloaded() && !o.is_complete();
            let status = format!(
                "{} of {}{}",
                format_bytes(o.loaded_bytes().max(o.preview().len() as u64).min(o.size())),
                format_bytes(o.size()),
                if o.pending().is_some() {
                    " · loading…"
                } else {
                    ""
                }
            );
            // Only the visible lines are built: a 1 MiB output costs what
            // a screenful does, and scrolling near its end loads more.
            let lines = o.expanded_line_count();
            let line_h = (style.small_font_size * 1.5).ceil();
            let lines_h = (lines as f32 * line_h).min(EXPANDED_MAX_H);
            let output_lines = uniform_list(
                entry_element_id("transcript-output", id),
                lines,
                cx.processor(move |this, range, window, cx| {
                    this.render_output_lines(id, range, line_h, window, cx)
                }),
            )
            .w_full()
            .h(px(lines_h));
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(mono_box_base().child(output_lines))
                .when(more, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(style.small_font_size))
                            .text_color(hsla(p.placeholder))
                            .child(status)
                            .when(o.pending().is_none(), |d| {
                                let entity = cx.entity().downgrade();
                                d.child(
                                    div()
                                        .debug_selector(move || {
                                            format!("transcript-load-more-{}", id.0)
                                        })
                                        .child(
                                            Link::new(
                                                entry_element_id("transcript-load-more", id),
                                                "Load more",
                                            )
                                            .on_click(move |window, cx| {
                                                if let Some(e) = entity.upgrade() {
                                                    e.update(cx, |t, cx| {
                                                        t.load_more(id, window, cx)
                                                    });
                                                }
                                            }),
                                        ),
                                )
                            }),
                    )
                })
                .into_any_element()
        });

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(4.))
            // Folded, only the header line is left in the frame.
            .py(px(if folded { 0. } else { 4. }))
            .rounded(px(style.frame_radius))
            .border_1()
            .border_color(line)
            .child(header)
            .when(!folded && !args.is_empty(), |d| {
                d.child(mono_box(args.to_string().into()).text_color(hsla(p.placeholder)))
            })
            .when_some(body, |d, b| d.child(b))
            .children(pictures)
            .into_any_element()
    }

    fn render_citations(
        &self,
        id: EntryId,
        items: &[Citation],
        style: &LaceStyle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity = cx.entity().downgrade();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .text_size(px(style.small_font_size))
            .children(items.iter().enumerate().map(|(i, c)| {
                let entity = entity.clone();
                let citation = c.clone();
                Link::new(
                    ElementId::from(SharedString::from(format!("transcript-cite-{}-{i}", id.0))),
                    format!("[{}] {}", i + 1, c.label),
                )
                .on_click(move |_, cx| {
                    if let Some(e) = entity.upgrade() {
                        let citation = citation.clone();
                        e.update(cx, |_, cx| {
                            cx.emit(TranscriptEvent::CitationClicked {
                                entry: id,
                                citation,
                            })
                        });
                    }
                })
            }))
            .into_any_element()
    }
}

/// Fill, outline, author mark and body ink for a message.
type MessageColors = (Rgba, Rgba, Rgba, Rgba);

fn message_colors(role: Role, style: &LaceStyle) -> MessageColors {
    let p = &style.active;
    // Yours: tinted with the accent, on the right. The agent's: a neutral
    // bubble on the left. Notices have an outline only.
    let (fill, edge, mark) = match role {
        Role::User => (
            paint::mix(p.window, p.accent, 0.14),
            paint::mix(p.window, p.accent, 0.45),
            p.accent,
        ),
        Role::Assistant => (
            paint::mix(p.window, p.text, 0.05),
            paint::mix(p.window, p.text, 0.16),
            p.text,
        ),
        Role::System => (p.window, paint::mix(p.window, p.text, 0.18), p.placeholder),
    };
    let fill = readable_fill(fill, p.window, p.text, style.text_ratio());
    let edge = paint::ensure(edge, p.window, style.border_ratio());
    let mark = paint::ensure(mark, fill, 3.0);
    let ink = paint::ensure(p.text, fill, style.text_ratio());
    (fill, edge, mark, ink)
}

/// Keep as much of a bubble's tint as its body ink can read on. A theme
/// guarantees its text on the host surface; a strong tint can make the same
/// floor impossible, so only that case moves the fill back toward the surface.
fn readable_fill(fill: Rgba, window: Rgba, ink: Rgba, ratio: f64) -> Rgba {
    let reads = |candidate| {
        let ink = paint::ensure(ink, candidate, ratio);
        lace_gpui::color::contrast_ratio(ink, candidate) >= ratio
    };
    if reads(fill) {
        return fill;
    }
    let (mut passing, mut failing) = (0.0, 1.0);
    for _ in 0..8 {
        let mid = (passing + failing) * 0.5;
        if reads(paint::mix(window, fill, mid)) {
            passing = mid;
        } else {
            failing = mid;
        }
    }
    paint::mix(window, fill, passing)
}

/// Stable, allocation-free element ID for an [`EntryId`] (`i64 -> u64` is
/// bijective, so negative scrollback IDs never collide with positive ones).
fn entry_element_id(prefix: &'static str, id: EntryId) -> ElementId {
    ElementId::from((prefix, id.0 as u64))
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

/// When an entry happened, small and quiet.
fn time_label(at: i64, style: &LaceStyle) -> AnyElement {
    div()
        .flex_none()
        .text_size(px(style.small_font_size))
        .text_color(hsla(style.active.placeholder))
        .child(time_text(at, jiff::Timestamp::now(), &jiff::tz::TimeZone::system()))
        .into_any_element()
}

/// `at` (seconds since the Unix epoch) as a clock in `zone` reads it: the time
/// of day, with the date before it unless `now` is the same day.
fn time_text(at: i64, now: jiff::Timestamp, zone: &jiff::tz::TimeZone) -> String {
    let Ok(at) = jiff::Timestamp::from_second(at) else {
        return String::new();
    };
    let at = at.to_zoned_datetime(zone.clone());
    let today = at.date() == now.to_zoned_datetime(zone.clone()).date();
    at.strftime(if today { "%H:%M" } else { "%Y-%m-%d %H:%M" }).to_string()
}

fn render_status(
    id: EntryId,
    kind: StatusKind,
    label: &SharedString,
    style: &LaceStyle,
) -> AnyElement {
    let line = hsla(paint::mix(style.active.window, style.active.text, 0.18));
    div()
        .id(entry_element_id("transcript-status", id))
        .role(AccessRole::Status)
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().h(px(1.)).bg(line))
        .child(Tag::new(label.clone()).tone(kind.tone()).pill())
        .child(div().flex_1().h(px(1.)).bg(line))
        .into_any_element()
}

/// The plain-text fallback: prose with preserved line breaks, and fenced
/// code in a monospace box.
fn plain_body(text: &str, style: &LaceStyle, mono: &SharedString) -> AnyElement {
    let p = &style.active;
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(split_fences(text).into_iter().map(|block| {
            match block {
                // One element per line, so while a message streams only its
                // last line is laid out afresh; the others hit the line cache.
                Block::Text(t) => div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .children(t.trim_end_matches('\n').split('\n').map(|line| {
                        let text = if line.is_empty() {
                            SharedString::default()
                        } else {
                            SharedString::from(line.to_string())
                        };
                        div().w_full().min_h(px(style.font_size * 1.3)).child(text)
                    }))
                    .into_any_element(),
                Block::Code { lang, body } => div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .rounded(px(style.control_radius))
                    .bg(hsla(p.base))
                    .when(!lang.is_empty(), |d| {
                        d.child(
                            div()
                                .px(px(8.))
                                .pt(px(4.))
                                .text_size(px(style.small_font_size))
                                .text_color(hsla(p.placeholder))
                                .child(SharedString::from(lang.to_string())),
                        )
                    })
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(6.))
                            .font_family(mono.clone())
                            .text_size(px(style.small_font_size))
                            .child(SharedString::from(body.trim_end_matches('\n').to_string())),
                    )
                    .into_any_element(),
            }
        }))
        .into_any_element()
}

impl Render for TranscriptView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.pictures.begin();
        let style = cx.lace().clone();
        // After the list, so it sees where this frame put the entries.
        let older = self.older.then(|| {
            let (list, view) = (self.list.clone(), cx.entity().downgrade());
            canvas(
                move |_, window, cx| {
                    if Self::near_first(&list) {
                        window.defer(cx, move |_, cx| {
                            let _ = view.update(cx, |t, cx| {
                                if std::mem::take(&mut t.older) {
                                    cx.emit(TranscriptEvent::OlderWanted);
                                    cx.notify();
                                }
                            });
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_0()
        });
        let overflow = Self::has_overflow(&self.list);
        let measured = {
            let list = self.list.clone();
            let owner = window.current_view();
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    if Self::has_overflow(&list) != overflow {
                        window.on_next_frame(move |_, cx| cx.notify(owner));
                    }
                },
            )
            .absolute()
            .size_0()
        };
        let scrollbar = overflow.then(|| {
            // The kit's theme is 14 px; this instance stays inside Lace's lane.
            let extent = style.scrollbar_width.max(2.0);
            let active = extent.min(6.0);
            let rest = style.scrollbar_rest.max(1.0).min(active);
            div()
                .relative()
                .w(px(extent))
                .h_full()
                .flex_none()
                .overflow_hidden()
                .debug_selector(|| "transcript-scrollbar".into())
                .child(
                    KitScrollbar::vertical(&self.list)
                        .id(crate::controls::child_id(&self.id, "scrollbar"))
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout()
                        .styles(move |styles| {
                            let thumb = |style: gpui_kit::base::ScrollbarThumbStyle, width: f32| {
                                style
                                    .width(px(width))
                                    .inset(px((extent - width) * 0.5))
                                    .min_length(px(crate::controls::chrome::HANDLE_MIN))
                            };
                            styles
                                .track(|style| style.width(px(extent)))
                                .track_hover(|style| style.width(px(extent)))
                                .track_active(|style| style.width(px(extent)))
                                .thumb(|style| thumb(style, rest))
                                .thumb_hover(|style| thumb(style, active))
                                .thumb_active(|style| thumb(style, active))
                        }),
                )
        });
        div()
            .id(self.id.clone())
            .track_focus(&self.focus)
            .role(AccessRole::Log)
            .aria_label("Transcript")
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(style.font_size))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .size_full()
                    .child(
                        list(
                            self.list.clone(),
                            cx.processor(|this, ix, window, cx| this.render_entry(ix, window, cx)),
                        )
                        .flex_1()
                        .min_w_0()
                        .size_full(),
                    )
                    .children(scrollbar)
                    .child(measured),
            )
            .children(older)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_says_its_date_on_any_other_day() {
        let zone = jiff::tz::TimeZone::fixed(jiff::tz::offset(2));
        let now: jiff::Timestamp = "2026-12-31T10:00:00Z".parse().unwrap();
        let at = |text: &str| text.parse::<jiff::Timestamp>().unwrap().as_second();
        assert_eq!(time_text(at("2026-12-31T07:05:59Z"), now, &zone), "09:05");
        assert_eq!(
            time_text(at("2026-12-30T22:30:00Z"), now, &zone),
            "00:30",
            "the day is the reader's, not UTC's"
        );
        assert_eq!(time_text(at("2026-12-30T21:30:00Z"), now, &zone), "2026-12-30 23:30");
        assert_eq!(time_text(i64::MAX, now, &zone), "", "no such time");
    }

    #[test]
    fn an_entry_keeps_the_time_it_is_given() {
        let mut m = TranscriptModel::new();
        let kind = EntryKind::Status { kind: StatusKind::Info, label: "x".into() };
        let id = m.push(kind.clone(), false);
        assert_eq!(m.entry(id).unwrap().at, None);
        m.set_time(id, Some(5)).unwrap();
        let older = m.prepend(vec![kind])[0];
        assert_eq!(m.entry(id).unwrap().at, Some(5));
        assert_eq!(m.entry(older).unwrap().at, None);
        assert_eq!(m.set_time(EntryId(99), None), Err(TranscriptError::UnknownEntry(EntryId(99))));
    }

    fn message_text(m: &TranscriptModel, id: EntryId) -> &str {
        match &m.entry(id).unwrap().kind {
            EntryKind::Message { text, .. } => text,
            _ => panic!("not a message"),
        }
    }

    #[test]
    fn deltas_concatenate_byte_exact_including_split_characters() {
        let mut m = TranscriptModel::new();
        let id = m.push(
            EntryKind::Message {
                role: Role::Assistant,
                text: String::new(),
            },
            true,
        );
        let full = "Grüße, 世界! 🎉 ```rust\nfn main() {}\n```";
        // Deltas on char boundaries of every width.
        let mut expected = String::new();
        for ch in full.chars() {
            let mut buf = [0; 4];
            let d = ch.encode_utf8(&mut buf);
            expected.push_str(d);
            assert_eq!(m.append_delta(id, d), Ok(expected.len()));
        }
        assert_eq!(message_text(&m, id), full);
        assert_eq!(message_text(&m, id).as_bytes(), full.as_bytes());
    }

    #[test]
    fn ten_thousand_deltas_stay_byte_exact() {
        let mut m = TranscriptModel::new();
        let id = m.push(
            EntryKind::Message {
                role: Role::Assistant,
                text: String::new(),
            },
            true,
        );
        let mut expected = String::new();
        for i in 0..10_000 {
            let d = format!("δ{i} ");
            expected.push_str(&d);
            m.append_delta(id, &d).unwrap();
        }
        assert_eq!(message_text(&m, id), expected);
    }

    #[test]
    fn deltas_to_unknown_or_wrong_entries_are_refused() {
        let mut m = TranscriptModel::new();
        let s = m.push(
            EntryKind::Status {
                kind: StatusKind::Done,
                label: "done".into(),
            },
            false,
        );
        assert_eq!(m.append_delta(s, "x"), Err(TranscriptError::WrongKind(s)));
        assert_eq!(
            m.append_delta(EntryId(9), "x"),
            Err(TranscriptError::UnknownEntry(EntryId(9)))
        );
        let t = m.push(
            EntryKind::ToolCall {
                name: "grep".into(),
                args: "a".into(),
                output: None,
                folded: true,
                status: ToolStatus::Running,
            },
            false,
        );
        assert_eq!(m.append_delta(t, "bc"), Ok(3), "tool arguments stream too");
    }

    #[test]
    fn ids_stay_ordered_across_append_and_prepend() {
        let mut m = TranscriptModel::new();
        let a = m.push(
            EntryKind::Status {
                kind: StatusKind::Info,
                label: "a".into(),
            },
            false,
        );
        let b = m.push(
            EntryKind::Status {
                kind: StatusKind::Info,
                label: "b".into(),
            },
            false,
        );
        let older = m.prepend(vec![
            EntryKind::Status {
                kind: StatusKind::Info,
                label: "x".into(),
            },
            EntryKind::Status {
                kind: StatusKind::Info,
                label: "y".into(),
            },
        ]);
        assert_eq!(older, vec![EntryId(-2), EntryId(-1)]);
        let c = m.push(
            EntryKind::Status {
                kind: StatusKind::Info,
                label: "c".into(),
            },
            false,
        );
        let order: Vec<_> = m.iter().map(|e| e.id).collect();
        assert_eq!(order, vec![EntryId(-2), EntryId(-1), a, b, c]);
        assert_eq!(m.index_of(a), Some(2));
        assert_eq!(m.index_of(c), Some(4));
        assert_eq!(m.index_of(EntryId(-3)), None);
        assert_eq!(m.index_of(EntryId(5)), None);
        match &m.get(0).unwrap().kind {
            EntryKind::Status { label, .. } => assert_eq!(label.as_ref(), "x"),
            _ => unreachable!(),
        }
    }

    fn tool(m: &mut TranscriptModel) -> EntryId {
        m.push(
            EntryKind::ToolCall {
                name: "read".into(),
                args: "{}".into(),
                output: None,
                folded: true,
                status: ToolStatus::Running,
            },
            false,
        )
    }

    #[test]
    fn inline_output_folds_and_expands_without_fetching() {
        let mut m = TranscriptModel::new();
        let id = tool(&mut m);
        m.set_tool_output(id, Some(ToolOutput::inline("short")), ToolStatus::Ok)
            .unwrap();
        assert_eq!(m.is_folded(id), Some(true));
        assert_eq!(m.toggle_fold(id), Ok(None));
        assert_eq!(m.is_folded(id), Some(false));
        assert_eq!(m.next_chunk(id), Err(TranscriptError::NotOffloaded(id)));
        assert_eq!(m.toggle_fold(id), Ok(None));
        assert_eq!(m.is_folded(id), Some(true));
    }

    #[test]
    fn a_one_mebibyte_output_moves_only_its_preview_until_expanded_then_loads_in_chunks() {
        // 1 MiB of multi-byte text so chunk edges split characters.
        let unit = "ab€😀\n"; // 1 + 1 + 3 + 4 + 1 = 10 bytes
        let mut full = String::new();
        while full.len() < 1024 * 1024 {
            full.push_str(unit);
        }
        let bytes = full.as_bytes();
        let size = bytes.len() as u64;

        let mut m = TranscriptModel::new();
        let id = tool(&mut m);
        let out = ToolOutput::offloaded(&full, size, "text/plain", "blake3:abc");
        assert!(out.preview().len() <= PREVIEW_BYTES);
        assert!(
            full.starts_with(out.preview()),
            "the preview is a prefix on a char boundary"
        );
        m.set_tool_output(id, Some(out), ToolStatus::Ok).unwrap();

        // "Load more" may ask even while folded; a failed request is cancelled.
        assert_eq!(
            m.next_chunk(id).unwrap().map(|r| r.offset),
            Some(0),
            "load-more works even folded"
        );
        m.cancel_chunk(id).unwrap();

        let mut req = m
            .set_folded(id, false)
            .unwrap()
            .expect("expanding asks for the first chunk");
        let mut requests = 0;
        loop {
            requests += 1;
            assert_eq!(req.blob.as_ref(), "blake3:abc");
            assert!(req.len as usize <= CHUNK_BYTES);
            assert_eq!(m.next_chunk(id), Ok(None), "one chunk in flight at a time");
            let (o, l) = (req.offset as usize, req.len as usize);
            let done = m.supply_chunk(id, req.offset, &bytes[o..o + l]).unwrap();
            if done {
                break;
            }
            req = m.next_chunk(id).unwrap().expect("more to load");
        }
        assert_eq!(requests, (size as usize).div_ceil(CHUNK_BYTES));
        let EntryKind::ToolCall {
            output: Some(o), ..
        } = &m.entry(id).unwrap().kind
        else {
            unreachable!()
        };
        assert_eq!(o.loaded(), bytes, "chunks join byte-exact");
        assert_eq!(o.expanded_text(), full);
        assert_eq!(
            o.expanded_line_count(),
            full.lines().count(),
            "the line index kept up across chunks"
        );
        assert_eq!(o.expanded_line(0), "ab€😀");
        assert_eq!(o.expanded_line(o.expanded_line_count() - 1), "ab€😀");
        assert_eq!(m.next_chunk(id), Ok(None), "complete: nothing more");

        // Releasing drops the bytes and folds; the preview stays.
        assert_eq!(m.release_chunks(id), Ok(bytes.len()));
        assert_eq!(m.is_folded(id), Some(true));
        let EntryKind::ToolCall {
            output: Some(o), ..
        } = &m.entry(id).unwrap().kind
        else {
            unreachable!()
        };
        assert!(o.loaded().is_empty());
        assert!(!o.preview().is_empty());
    }

    #[test]
    fn empty_chunk_on_incomplete_output_errors_and_pauses_autoload() {
        let mut m = TranscriptModel::new();
        let id = tool(&mut m);
        m.set_tool_output(
            id,
            Some(ToolOutput::offloaded("preview", 100, "text/plain", "h")),
            ToolStatus::Ok,
        )
        .unwrap();
        let req = m.set_folded(id, false).unwrap().unwrap();
        assert_eq!(req.offset, 0);
        assert_eq!(
            m.supply_chunk(id, 0, &[]),
            Err(TranscriptError::EmptyChunk {
                entry: id,
                offset: 0
            })
        );
        let EntryKind::ToolCall {
            output: Some(o), ..
        } = &m.entry(id).unwrap().kind
        else {
            unreachable!()
        };
        assert!(o.pending().is_none(), "pending cleared after empty chunk");
        assert!(o.is_autoload_paused(), "autoload paused to stop looping");

        // Supplying non-empty bytes clears the pause.
        assert_eq!(m.supply_chunk(id, 0, b"hello"), Ok(false));
        let EntryKind::ToolCall {
            output: Some(o), ..
        } = &m.entry(id).unwrap().kind
        else {
            unreachable!()
        };
        assert!(!o.is_autoload_paused());

        // Zero-size offloaded output completes cleanly on an empty chunk.
        let z = tool(&mut m);
        m.set_tool_output(
            z,
            Some(ToolOutput::offloaded("", 0, "text/plain", "empty")),
            ToolStatus::Ok,
        )
        .unwrap();
        assert_eq!(m.supply_chunk(z, 0, &[]), Ok(true));
    }

    #[test]
    fn chunks_out_of_order_are_refused_and_overlong_chunks_clamped() {
        let mut m = TranscriptModel::new();
        let id = tool(&mut m);
        m.set_tool_output(
            id,
            Some(ToolOutput::offloaded("he", 5, "text/plain", "h")),
            ToolStatus::Ok,
        )
        .unwrap();
        let req = m.set_folded(id, false).unwrap().unwrap();
        assert_eq!((req.offset, req.len), (0, 5));
        assert_eq!(
            m.supply_chunk(id, 3, b"lo"),
            Err(TranscriptError::OutOfOrder {
                entry: id,
                expected: 0,
                got: 3
            })
        );
        assert_eq!(m.supply_chunk(id, 0, b"hel"), Ok(false));
        assert_eq!(m.supply_chunk(id, 3, b"lo and more"), Ok(true));
        let EntryKind::ToolCall {
            output: Some(o), ..
        } = &m.entry(id).unwrap().kind
        else {
            unreachable!()
        };
        assert_eq!(o.loaded(), b"hello");
    }

    #[test]
    fn expanded_text_handles_oversized_preview_and_invalid_utf8_bytes() {
        // When size < preview.len(), completion switches to the fetched text.
        let mut m = TranscriptModel::new();
        let id = tool(&mut m);
        m.set_tool_output(
            id,
            Some(ToolOutput::offloaded(
                "longer preview",
                4,
                "text/plain",
                "s",
            )),
            ToolStatus::Ok,
        )
        .unwrap();
        assert_eq!(m.supply_chunk(id, 0, b"tiny"), Ok(true));
        let EntryKind::ToolCall {
            output: Some(o), ..
        } = &m.entry(id).unwrap().kind
        else {
            unreachable!()
        };
        assert_eq!(o.expanded_text(), "tiny");
        assert_eq!(o.expanded_line(0), "tiny");

        // Genuine invalid UTF-8 byte in the middle renders U+FFFD instead of
        // truncating the rest of the output.
        let id2 = tool(&mut m);
        m.set_tool_output(
            id2,
            Some(ToolOutput::offloaded(
                "ok",
                9,
                "application/octet-stream",
                "b",
            )),
            ToolStatus::Ok,
        )
        .unwrap();
        assert_eq!(m.supply_chunk(id2, 0, b"ok\xff\nrest!"), Ok(true));
        let EntryKind::ToolCall {
            output: Some(o2), ..
        } = &m.entry(id2).unwrap().kind
        else {
            unreachable!()
        };
        assert_eq!(o2.expanded_text(), "ok\u{FFFD}\nrest!");
        assert_eq!(o2.expanded_line_count(), 2);
        assert_eq!(o2.expanded_line(0), "ok\u{FFFD}");
        assert_eq!(o2.expanded_line(1), "rest!");
    }

    #[test]
    fn expanded_text_shows_the_preview_until_more_has_arrived() {
        let mut o = ToolOutput::offloaded("préview", 100, "text/plain", "h");
        assert_eq!(o.expanded_text(), "préview");
        o.loaded = "pr\u{e9}view and the rest".as_bytes()[..3].to_vec(); // "pr" + half of 'é'
        assert_eq!(
            o.expanded_text(),
            "préview",
            "a shorter fetch keeps the preview"
        );
        o.loaded = "préview and the rest".as_bytes().to_vec();
        assert_eq!(o.expanded_text(), "préview and the rest");
    }

    #[test]
    fn expanded_lines_follow_the_preview_then_the_fetched_bytes() {
        let inline = ToolOutput::inline("one\r\ntwo\n\nfour\n");
        assert_eq!(
            inline.expanded_line_count(),
            4,
            "a final break starts no line"
        );
        let lines: Vec<_> = (0..4).map(|i| inline.expanded_line(i)).collect();
        assert_eq!(lines, vec!["one", "two", "", "four"]);
        assert_eq!(inline.expanded_line(9), "", "out of range is empty");
        assert_eq!(ToolOutput::inline("").expanded_line_count(), 1);

        let mut m = TranscriptModel::new();
        let id = tool(&mut m);
        m.set_tool_output(
            id,
            Some(ToolOutput::offloaded("a\nb", 10, "text/plain", "h")),
            ToolStatus::Ok,
        )
        .unwrap();
        m.set_folded(id, false).unwrap();
        let line_count = |m: &TranscriptModel| match &m.entry(id).unwrap().kind {
            EntryKind::ToolCall {
                output: Some(o), ..
            } => (0..o.expanded_line_count())
                .map(|i| o.expanded_line(i).to_string())
                .collect::<Vec<_>>(),
            _ => unreachable!(),
        };
        assert_eq!(
            line_count(&m),
            vec!["a", "b"],
            "the preview until more arrives"
        );
        m.supply_chunk(id, 0, b"a\nb").unwrap();
        m.supply_chunk(id, 3, b"c\nd").unwrap();
        assert_eq!(line_count(&m), vec!["a", "bc", "d"]);
        m.supply_chunk(id, 6, "\n€".as_bytes()).unwrap();
        assert_eq!(line_count(&m), vec!["a", "bc", "d", "€"]);
    }

    #[test]
    fn preview_cut_and_utf8_prefix_respect_character_boundaries() {
        assert_eq!(preview_cut("hello", 10), "hello");
        assert_eq!(preview_cut("hello", 3), "hel");
        assert_eq!(preview_cut("a€b", 2), "a", "the euro sign is three bytes");
        assert_eq!(preview_cut("a€b", 4), "a€");
        assert_eq!(valid_utf8_prefix("a€".as_bytes()), "a€");
        assert_eq!(valid_utf8_prefix(&"a€".as_bytes()[..2]), "a");
        assert_eq!(valid_utf8_prefix(&[]), "");
    }

    #[test]
    fn byte_sizes_read_naturally() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(4096), "4.0 KiB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MiB");
        assert_eq!(format_bytes(1536 * 1024 * 1024), "1.5 GiB");
    }

    #[test]
    fn stale_chunk_after_release_is_ignored_by_generation() {
        let mut m = TranscriptModel::new();
        let id = tool(&mut m);
        m.set_tool_output(
            id,
            Some(ToolOutput::offloaded("preview", 100, "text/plain", "h")),
            ToolStatus::Ok,
        )
        .unwrap();
        let gen0 = match &m.entry(id).unwrap().kind {
            EntryKind::ToolCall {
                output: Some(o), ..
            } => o.generation(),
            _ => unreachable!(),
        };
        m.set_folded(id, false).unwrap();
        m.supply_chunk_for(id, gen0, 0, b"first").unwrap();
        assert_eq!(m.release_chunks(id), Ok(5));
        let gen1 = match &m.entry(id).unwrap().kind {
            EntryKind::ToolCall {
                output: Some(o), ..
            } => o.generation(),
            _ => unreachable!(),
        };
        assert_ne!(gen0, gen1);
        // Late chunk from gen0 is ignored cleanly instead of failing OutOfOrder.
        assert_eq!(m.supply_chunk_for(id, gen0, 5, b"stale"), Ok(false));
        let EntryKind::ToolCall {
            output: Some(o), ..
        } = &m.entry(id).unwrap().kind
        else {
            unreachable!()
        };
        assert!(o.loaded().is_empty());
        // Fresh chunk for gen1 succeeds normally.
        assert_eq!(m.supply_chunk_for(id, gen1, 0, b"fresh"), Ok(false));
    }

    #[test]
    fn fences_respect_commonmark_length_info_string_and_indent() {
        assert_eq!(
            split_fences("```inline```\nafter"),
            vec![Block::Text("```inline```\nafter")],
            "backtick in info string is not a fence"
        );
        assert_eq!(
            split_fences("````md\n```\ninner\n```\n````\ntail"),
            vec![
                Block::Code {
                    lang: "md",
                    body: "```\ninner\n```\n",
                },
                Block::Text("tail"),
            ],
            "shorter closing fence stays inside 4-backtick block"
        );
        assert_eq!(
            split_fences("    ```rust\n    not fenced\n"),
            vec![Block::Text("    ```rust\n    not fenced\n")],
            "4-space indent is not a fence"
        );
        assert_eq!(
            split_fences("   ```rs\n   code\n   ```"),
            vec![Block::Code {
                lang: "rs",
                body: "   code\n",
            }],
            "3-space indent is allowed"
        );
    }

    #[test]
    fn fences_split_prose_from_code_and_tolerate_an_open_fence() {
        let text = "Intro\n```rust\nfn a() {}\n```\nOutro";
        assert_eq!(
            split_fences(text),
            vec![
                Block::Text("Intro\n"),
                Block::Code {
                    lang: "rust",
                    body: "fn a() {}\n"
                },
                Block::Text("Outro"),
            ]
        );
        assert_eq!(
            split_fences("x\n~~~\nstreaming"),
            vec![
                Block::Text("x\n"),
                Block::Code {
                    lang: "",
                    body: "streaming"
                }
            ]
        );
        assert_eq!(
            split_fences("```\n"),
            vec![Block::Code { lang: "", body: "" }]
        );
        assert_eq!(split_fences(""), vec![]);
        assert_eq!(
            split_fences("``` py\n```"),
            vec![Block::Code {
                lang: "py",
                body: ""
            }]
        );
    }

    #[test]
    fn message_actions_default_to_copy_and_streaming_keeps_only_copy() {
        assert_eq!(
            MessageActions::default(),
            MessageActions { copy: true, reply: false, fork: false, rewind: false }
        );
        let all = MessageActions { copy: true, reply: true, fork: true, rewind: true };
        for action in [
            MessageAction::Copy,
            MessageAction::Reply,
            MessageAction::Fork,
            MessageAction::Rewind,
        ] {
            assert!(all.allows(action, false), "{action:?} on a finished message");
        }
        assert!(all.allows(MessageAction::Copy, true));
        for action in [MessageAction::Reply, MessageAction::Fork, MessageAction::Rewind] {
            assert!(!all.allows(action, true), "{action:?} while streaming");
        }
        assert!(!MessageActions { copy: false, reply: false, fork: false, rewind: false }
            .allows(MessageAction::Copy, false));
    }

    #[test]
    fn message_colors_read_on_canvas_and_panel_in_every_preset() {
        for spec in lace_gpui::themes::ALL.iter() {
            let tokens = lace_gpui::build(spec);
            for panel in [false, true] {
                let mut style = LaceStyle::new(spec, &tokens);
                style.active = crate::style::Palette::active(&tokens, panel);
                let host = if panel { "panel" } else { "canvas" };
                for role in [Role::User, Role::Assistant, Role::System] {
                    let (fill, edge, _, ink) = message_colors(role, &style);
                    for (color, background, wanted, name) in [
                        (ink, fill, style.text_ratio(), "body ink"),
                        (edge, style.active.window, style.border_ratio(), "bubble edge"),
                    ] {
                        let ratio = lace_gpui::color::contrast_ratio(color, background);
                        assert!(
                            ratio >= wanted - 0.01,
                            "{} {host} {role:?} {name}: {ratio:.2} < {wanted:.2}",
                            style.name
                        );
                    }
                }
            }
        }
    }

    fn branch(id: &str, current: bool, shared: Option<EntryId>) -> BranchLine {
        BranchLine {
            id: id.into(),
            label: format!("Branch {id}").into(),
            current,
            shared,
        }
    }

    fn branch_model(len: usize) -> TranscriptModel {
        let mut model = TranscriptModel::new();
        for i in 0..len {
            model.push(
                EntryKind::Status {
                    kind: StatusKind::Info,
                    label: i.to_string().into(),
                },
                false,
            );
        }
        model
    }

    #[test]
    fn branch_rows_need_two_branches_and_one_shown_branch() {
        let model = branch_model(2);
        assert!(branches::row(&[], &model, 0).is_none());
        assert!(branches::row(&[branch("main", true, None)], &model, 0).is_none());
        assert!(branches::row(
            &[branch("a", false, None), branch("b", false, None)],
            &model,
            0,
        )
        .is_none());
        assert!(branches::row(&[branch("main", true, None), branch("b", false, None)], &model, 9)
            .is_none());
    }

    #[test]
    fn branch_rows_fork_at_the_shared_entry_and_join_after_prepend() {
        let mut model = branch_model(3);
        let lines = vec![
            branch("main", true, None),
            branch("topic", false, Some(EntryId(1))),
            branch("old", false, None),
        ];
        let first = branches::row(&lines, &model, 0).unwrap();
        assert_eq!(first.lanes.len(), 3);
        assert!(first.lanes[0].current);
        assert_eq!(first.lanes[0].piece, branches::LanePiece::Line);
        assert_eq!(first.lanes[1].piece, branches::LanePiece::None);
        assert_eq!(first.lanes[2].piece, branches::LanePiece::Line);
        assert!(!first.dot);

        let shared = branches::row(&lines, &model, 1).unwrap();
        assert_eq!(shared.lanes[1].piece, branches::LanePiece::Fork);
        assert!(shared.dot);
        assert_eq!(shared.lanes[1].tone, 0);
        assert_eq!(shared.lanes[2].tone, 1);
        let after = branches::row(&lines, &model, 2).unwrap();
        assert_eq!(after.lanes[1].piece, branches::LanePiece::Line);
        assert!(!after.dot);

        let _ = model.prepend(vec![
            EntryKind::Status { kind: StatusKind::Info, label: "older".into() },
            EntryKind::Status { kind: StatusKind::Info, label: "oldest".into() },
        ]);
        let moved = branches::row(&lines, &model, 3).unwrap();
        assert_eq!(moved.lanes[1].piece, branches::LanePiece::Fork);
        assert!(moved.dot);
    }

    #[test]
    fn branch_rows_put_the_shown_lane_first_and_cap_the_gutter() {
        let model = branch_model(2);
        let lines = vec![
            branch("topic", false, Some(EntryId(99))),
            branch("main", true, None),
        ];
        let row = branches::row(&lines, &model, 0).unwrap();
        assert_eq!(row.lanes[0].branch.id.as_ref(), "main");
        assert_eq!(row.lanes[1].branch.id.as_ref(), "topic");
        assert_eq!(
            row.lanes[1].piece,
            branches::LanePiece::Line,
            "a shared entry outside the loaded model starts at the top"
        );

        let lines: Vec<BranchLine> = (0..8)
            .map(|i| branch(&format!("b{i}"), i == 0, None))
            .collect();
        let row = branches::row(&lines, &model, 0).unwrap();
        assert_eq!(row.lanes.len(), branches::MAX_LANES);
        assert_eq!(row.hidden, 2);
        assert_eq!(row.tooltip(5).as_ref(), "Branch b5 · and 2 more");
        assert!(row.tooltip(99).is_empty());
    }
}

//! The file dialog: places on the left, the folder's files, a name.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::SystemTime;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::gpui::{
    div, prelude::FluentBuilder, px, AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, PathPromptOptions,
    PromptResponse, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Task, Window,
};

use super::file_icons::{self, FileIcons, IconKey};
use super::{overlay, DialogFrame};
use crate::controls::{item_row_div, nth_id, Alert, CheckBox, CheckState, LineEdit, PushButton, Tone, ToolButton};
use crate::icons;
use crate::style::{hsla, paint, rules, ActiveStyle, LaceStyle, State};
use crate::views::{Align, Column, Delegate, ItemModel, ItemView, Mode, ModelEvent, Value, ViewEvent};

const FOLDER: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 18V6.5A1.5 1.5 0 0 1 4.500 5H9l2.500 3h8A1.500 1.500 0 0 1 21 9.500V18a1.500 1.500 0 0 1-1.500 1.500h-15A1.500 1.500 0 0 1 3 18z"/></svg>"#;
const FILE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M13.500 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8.500zM13.500 3v5.500H19"/></svg>"#;
const HOME: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.500 11.500L12 4l8.500 7.500M6 10v9.500h12V10M10 19.500V14h4v5.500"/></svg>"#;
const DESKTOP: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 4.500h16v11.500H4zM8 20h8M12 16v4"/></svg>"#;
const DOWNLOADS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4v11M7 10.500l5 5 5-5M4.500 20h15"/></svg>"#;
const DRIVE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 13h16v6H4zM4 13l3-8h10l3 8M16 16h.01"/></svg>"#;
const UP: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19.500V5M5.500 11.500L12 5l6.500 6.500"/></svg>"#;

/// What a file dialog asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileMode {
    /// An existing file.
    Open,
    /// A file to write, which may be new.
    Save,
    /// An existing folder.
    Folder,
}

/// What a [`FileDialog`] asks, and where it starts.
#[derive(Clone, Debug)]
pub struct FileDialogOptions {
    pub(super) title: SharedString,
    mode: FileMode,
    accept: SharedString,
    dir: Option<PathBuf>,
    name: String,
    kinds: SharedString,
    extensions: Vec<String>,
}

impl FileDialogOptions {
    fn new(title: impl Into<SharedString>, mode: FileMode, accept: &'static str) -> Self {
        Self {
            title: title.into(),
            mode,
            accept: accept.into(),
            dir: None,
            name: String::new(),
            kinds: SharedString::default(),
            extensions: Vec::new(),
        }
    }

    /// Ask for an existing file.
    pub fn open(title: impl Into<SharedString>) -> Self {
        Self::new(title, FileMode::Open, "Open")
    }

    /// Ask where to save a file. The dialog asks before it gives one that
    /// exists.
    pub fn save(title: impl Into<SharedString>) -> Self {
        Self::new(title, FileMode::Save, "Save")
    }

    /// Ask for a folder.
    pub fn folder(title: impl Into<SharedString>) -> Self {
        Self::new(title, FileMode::Folder, "Select Folder")
    }

    /// The button that takes the choice.
    pub fn accept(mut self, label: impl Into<SharedString>) -> Self {
        self.accept = label.into();
        self
    }

    /// Start in `dir` (default, and when it is gone: the home folder).
    pub fn dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.dir = Some(dir.into());
        self
    }

    /// Start with the file name `name`.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Show only files with one of `extensions` (without the dot), called
    /// `kinds`, until the person asks for all. A name saved without an
    /// extension gets the first.
    pub fn filter(
        mut self,
        kinds: impl Into<SharedString>,
        extensions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.kinds = kinds.into();
        self.extensions = extensions.into_iter().map(|e| e.into().to_lowercase()).collect();
        self
    }
}

/// One file or folder of the folder shown.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    name: String,
    folder: bool,
    size: u64,
    changed: Option<SystemTime>,
    icon: IconKey,
}

/// One of the folders on the left.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    label: String,
    icon: &'static [u8],
    path: PathBuf,
}

/// A dialog that asks for a file or a folder ([`super::pick_path`]).
pub struct FileDialog {
    options: FileDialogOptions,
    dir: PathBuf,
    /// Everything in `dir`, and what of it is listed, in the order drawn.
    entries: Vec<Entry>,
    shown: Rc<RefCell<Vec<Entry>>>,
    /// Which reading of a folder is the last one asked for.
    reading: usize,
    all: bool,
    order: (usize, bool),
    places: Vec<Place>,
    /// What went wrong last.
    problem: Option<String>,
    /// The file that exists, and may be replaced.
    replace: Option<PathBuf>,
    /// The name of a folder being made.
    making: Option<Entity<InputState>>,
    chosen: Option<PathBuf>,
    path: Entity<InputState>,
    name: Entity<InputState>,
    list: Entity<ItemView>,
    model: Entity<ItemModel>,
    /// The side the icons were asked for in, device px; 0 when more are due.
    icon_side: u32,
    /// The icons being read: what is listed next puts its own first.
    icons: Task<()>,
    /// The first thing to take the keyboard.
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PromptResponse> for FileDialog {}

impl Focusable for FileDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FileDialog {
    /// A dialog for `options`. Show it with [`super::pick_path`].
    pub fn new(options: FileDialogOptions, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dir = options
            .dir
            .clone()
            .filter(|d| d.is_dir())
            .or_else(dirs::home_dir)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let dir = std::path::absolute(&dir).unwrap_or(dir);
        let path = cx.new(|cx| InputState::new(window, cx));
        let name = cx.new(|cx| InputState::new(window, cx).default_value(options.name.clone()));
        let shown = Rc::new(RefCell::new(Vec::new()));
        let model = cx.new(|_| ItemModel::lazy_table(["Name", "Changed", "Size"], 0).cache_limit(usize::MAX));
        let rows = shown.clone();
        let list = cx.new(|cx| {
            ItemView::new(&model, Mode::Table, cx)
                .column(0, Column::stretch().delegate(name_cell(rows)))
                .column(1, Column::fixed(130.0).delegate(Delegate::ReadOnly))
                .column(2, Column::fixed(80.0).delegate(Delegate::ReadOnly).align(Align::Right))
                .grid(false)
                .alternating(false)
                .sorting(true)
        });
        let enter = |of: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            move |this: &mut Self, _: &Entity<InputState>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>| {
                match ev {
                    InputEvent::PressEnter { .. } => of(this, window, cx),
                    InputEvent::Change => this.settle(cx),
                    _ => {}
                }
            }
        };
        let subscriptions = vec![
            cx.subscribe_in(&path, window, enter(Self::go_to_typed)),
            cx.subscribe_in(&name, window, enter(Self::accept)),
            cx.subscribe_in(&list, window, |this, _, ev: &ViewEvent, window, cx| match ev {
                ViewEvent::SelectionChanged => this.selected(window, cx),
                ViewEvent::Activated(row) => this.activated(*row, window, cx),
                _ => {}
            }),
            cx.subscribe(&model, |this, _, ev: &ModelEvent, cx| {
                if let ModelEvent::Sorted { column, ascending } = ev {
                    this.order = (*column, *ascending);
                    this.show(cx);
                }
            }),
        ];
        // A name to type starts in its field, selected; else the list has the
        // keyboard.
        let focus = if options.mode == FileMode::Save { name.focus_handle(cx) } else { list.focus_handle(cx) };
        if options.mode == FileMode::Save {
            name.update(cx, |s, cx| s.select_all(window, cx));
        }
        let mut dialog = Self {
            options,
            dir: PathBuf::new(),
            entries: Vec::new(),
            shown,
            reading: 0,
            all: false,
            order: (0, true),
            places: Vec::new(),
            problem: None,
            replace: None,
            making: None,
            chosen: None,
            path,
            name,
            list,
            model,
            icon_side: 0,
            icons: Task::ready(()),
            focus,
            _subscriptions: subscriptions,
        };
        cx.default_global::<FileIcons>();
        cx.on_release(|_, cx| FileIcons::drop_single(cx)).detach();
        dialog.go(dir, window, cx);
        // Asking for the drives can take a while, for one that sleeps.
        cx.spawn(async move |this, cx| {
            let places = cx.background_spawn(async { places() }).await;
            let _ = this.update(cx, |this, cx| {
                this.places = places;
                this.icon_side = 0;
                cx.notify();
            });
        })
        .detach();
        dialog
    }

    /// The path chosen, once the dialog has answered.
    pub fn chosen(&self) -> Option<&Path> {
        self.chosen.as_deref()
    }

    /// The folder shown.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The names listed, in order.
    pub fn listed(&self) -> Vec<String> {
        self.shown.borrow().iter().map(|e| e.name.clone()).collect()
    }

    /// Show folder `dir`.
    pub fn go(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.reading += 1;
        let reading = self.reading;
        let read = dir.clone();
        cx.spawn_in(window, async move |this, cx| {
            let found = cx.background_spawn(async move { list_folder(&read) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.reading != reading {
                    return;
                }
                match found {
                    Ok(entries) => {
                        this.dir = dir;
                        this.entries = entries;
                        this.making = None;
                        this.replace = None;
                        this.problem = None;
                        this.show(cx);
                    }
                    Err(e) => this.problem = Some(format!("{} cannot be shown: {e}", dir.display())),
                }
                let text = this.dir.display().to_string();
                this.path.update(cx, |s, cx| s.set_value(text, window, cx));
                cx.notify();
            });
        })
        .detach();
    }

    /// List the folder's entries: those the filter lets through, in order.
    fn show(&mut self, cx: &mut Context<Self>) {
        let extensions: &[String] = if self.all { &[] } else { &self.options.extensions };
        let only_folders = self.options.mode == FileMode::Folder;
        let mut shown: Vec<Entry> =
            self.entries.iter().filter(|e| listed(e, extensions, only_folders)).cloned().collect();
        shown.sort_by(|a, b| compare(a, b, self.order));
        let zone = jiff::tz::TimeZone::system();
        let cells: Vec<Vec<Value>> = shown
            .iter()
            .map(|e| {
                let size = if e.folder { String::new() } else { size_text(e.size) };
                let changed = e.changed.map(|t| changed_text(t, &zone)).unwrap_or_default();
                vec![Value::Text(e.name.clone().into()), Value::Text(changed.into()), Value::Text(size.into())]
            })
            .collect();
        *self.shown.borrow_mut() = shown;
        self.icon_side = 0;
        self.model.update(cx, |m, cx| {
            m.reset_rows(cells.len());
            m.fill_rows(0, cells);
            cx.notify();
        });
        cx.notify();
    }

    /// Read the icons of what is shown that are not here yet, `side` device
    /// px wide, a few at a time.
    fn read_icons(&mut self, side: u32, cx: &mut Context<Self>) {
        const AT_ONCE: usize = 24;
        self.icon_side = side;
        let mut due: Vec<(IconKey, PathBuf)> = Vec::new();
        {
            let have = cx.global::<FileIcons>();
            let mut seen = std::collections::HashSet::new();
            let shown = self.shown.borrow();
            let places = self.places.iter().map(|p| (IconKey::Path(p.path.clone()), p.path.clone()));
            let entries = shown.iter().map(|e| (e.icon.clone(), self.dir.join(&e.name)));
            for (key, path) in places.chain(entries) {
                if !have.has(&key, side) && seen.insert(key.clone()) {
                    due.push((key, path));
                }
            }
        }
        // The kinds, which most of the list waits for, before single files.
        due.sort_by_key(|(key, _)| matches!(key, IconKey::Path(_)));
        self.icons = cx.spawn(async move |this, cx| {
            for some in due.chunks(AT_ONCE) {
                let paths = some.iter().map(|(_, path)| path.clone()).collect();
                let icons = cx.background_spawn(async move { file_icons::read(paths, side) }).await;
                let drawn = this.update(cx, |this, cx| {
                    let have = cx.global_mut::<FileIcons>();
                    for ((key, _), icon) in some.iter().zip(icons) {
                        have.put(key.clone(), side, icon);
                    }
                    this.list.update(cx, |_, cx| cx.notify());
                    cx.notify();
                });
                if drawn.is_err() {
                    return;
                }
            }
        });
    }

    /// The entry selected in the list.
    fn entry(&self, cx: &App) -> Option<Entry> {
        let row = self.list.read(cx).selection().first().copied()?;
        self.shown.borrow().get(row).cloned()
    }

    /// Typing goes on: what was asked or wrong before is over.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if self.problem.take().is_some() | self.replace.take().is_some() {
            cx.notify();
        }
    }

    /// A file selected in the list is the name to take.
    fn selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle(cx);
        if let Some(entry) = self.entry(cx).filter(|e| !e.folder) {
            self.name.update(cx, |s, cx| s.set_value(entry.name, window, cx));
        }
        cx.notify();
    }

    /// A double-click or Enter in the list: into a folder, or take the file.
    fn activated(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.shown.borrow().get(row).cloned() else { return };
        if entry.folder {
            self.go(self.dir.join(entry.name), window, cx);
        } else {
            self.name.update(cx, |s, cx| s.set_value(entry.name, window, cx));
            self.accept(window, cx);
        }
    }

    /// The folder around this one.
    fn up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
            self.go(parent, window, cx);
        }
    }

    /// Enter in the path field: show that folder, or take that file.
    fn go_to_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = typed_path(&self.path.read(cx).value());
        let to = self.dir.join(typed);
        if to.is_dir() || self.options.mode == FileMode::Folder {
            self.go(to, window, cx);
        } else {
            self.take(to, window, cx);
        }
    }

    /// The accept button, or Enter in the name field.
    pub fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entry = self.entry(cx);
        if self.options.mode == FileMode::Folder {
            let at = entry.map_or_else(|| self.dir.clone(), |e| self.dir.join(e.name));
            return self.finish(at, cx);
        }
        let typed = typed_path(&self.name.read(cx).value());
        if typed.as_os_str().is_empty() {
            if let Some(folder) = entry.filter(|e| e.folder) {
                self.go(self.dir.join(folder.name), window, cx);
            }
            return;
        }
        self.take(self.dir.join(typed), window, cx);
    }

    /// Take the file `path`, if it can be opened or saved to.
    fn take(&mut self, mut path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if path.is_dir() {
            if path != self.dir {
                self.name.update(cx, |s, cx| s.set_value("", window, cx));
            }
            return self.go(path, window, cx);
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if self.options.mode == FileMode::Open {
            if !path.is_file() {
                return self.say(format!("There is no file “{name}” here."), cx);
            }
            return self.finish(path, cx);
        }
        if path.extension().is_none()
            && let Some(extension) = self.options.extensions.first()
        {
            path = path.with_file_name(format!("{name}.{extension}"));
        }
        if !path.parent().is_some_and(Path::is_dir) {
            return self.say(format!("There is no folder for “{name}” there."), cx);
        }
        if path.exists() {
            self.problem = None;
            self.replace = Some(path);
            cx.notify();
            return;
        }
        self.finish(path, cx);
    }

    fn say(&mut self, problem: String, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        cx.notify();
    }

    fn finish(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.chosen = Some(path);
        cx.emit(PromptResponse(0));
    }

    /// Close without a choice.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.chosen = None;
        cx.emit(PromptResponse(0));
    }

    /// Ask for a new folder's name, or stop asking.
    fn toggle_making(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.making.take().is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Name of the new folder"));
            input.update(cx, |s, cx| s.focus(window, cx));
            let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.make_folder(window, cx);
                }
            });
            self._subscriptions.push(sub);
            self.making = Some(input);
        }
        cx.notify();
    }

    fn make_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = &self.making else { return };
        let name = input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let path = self.dir.join(&name);
        match std::fs::create_dir(&path) {
            Ok(()) => {
                window.focus(&self.focus, cx);
                self.go(path, window, cx);
            }
            Err(e) => self.say(format!("“{name}” cannot be made: {e}"), cx),
        }
    }

    /// The system's own dialog, for what only it reaches.
    fn ask_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.options.mode;
        let answer: gpui_kit::gpui::Task<Option<PathBuf>> = if mode == FileMode::Save {
            let name = self.name.read(cx).value().to_string();
            let rx = cx.prompt_for_new_path(&self.dir, Some(&name));
            cx.background_spawn(async move { rx.await.ok()?.ok()? })
        } else {
            let rx = cx.prompt_for_paths(PathPromptOptions {
                files: mode == FileMode::Open,
                directories: mode == FileMode::Folder,
                multiple: false,
                prompt: Some(self.options.accept.clone()),
            });
            cx.background_spawn(async move { rx.await.ok()?.ok()??.into_iter().next() })
        };
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = answer.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                // It has asked about replacing the file it names, not about
                // the one with the extension added.
                if mode == FileMode::Save && path.extension().is_none() {
                    this.take(path, window, cx);
                } else {
                    this.finish(path, cx);
                }
            });
        })
        .detach();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        match ev.keystroke.key.as_str() {
            "escape" => {
                if self.replace.take().is_none() && self.making.take().is_none() {
                    self.cancel(cx);
                } else {
                    window.focus(&self.focus, cx);
                    cx.notify();
                }
            }
            "backspace" => self.up(window, cx),
            "up" if m.alt => self.up(window, cx),
            "tab" => {
                let mut stops = vec![self.path.focus_handle(cx), self.list.focus_handle(cx)];
                if self.options.mode != FileMode::Folder {
                    stops.push(self.name.focus_handle(cx));
                }
                let n = stops.len();
                let at = stops.iter().position(|f| f.contains_focused(window, cx)).unwrap_or(n - 1);
                window.focus(&stops[(at + if m.shift { n - 1 } else { 1 }) % n], cx);
            }
            // The field has said it: it is no text for it as well.
            "enter" => {}
            // Text for the field that has the keyboard: stopped, it would not
            // arrive.
            _ => return,
        }
        cx.stop_propagation();
    }

    // ---------------------------------------------------------------- drawing

    /// A button under debug selector `id`, which runs `f` on the dialog.
    fn button(
        &self,
        id: &'static str,
        button: impl FnOnce(gpui_kit::gpui::ElementId) -> PushButton,
        f: fn(&mut Self, &mut Window, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> AnyElement {
        let handle = cx.entity().downgrade();
        let button = button(id.into()).on_click(move |window, cx| {
            let _ = handle.update(cx, |this, cx| f(this, window, cx));
        });
        div().flex_none().debug_selector(move || id.into()).child(button).into_any_element()
    }

    fn places(&self, style: &LaceStyle, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let k = style.font_scale;
        let rows = self.places.iter().enumerate().map(|(i, place)| {
            let here = place.path == self.dir;
            let s = State { selected: here, ..State::NORMAL };
            let (_, ink) = rules::item_row(style, s);
            let (over, _) = rules::item_row(style, State { hovered: true, ..State::NORMAL });
            let to = place.path.clone();
            let selector = format!("file:place:{}", place.label);
            item_row_div(style, s)
                .id(nth_id(&"file-dialog".into(), "place", i))
                .debug_selector(move || selector)
                .h(px(26. * k))
                .px(px(8.))
                .gap(px(8.))
                .rounded(px(style.control_radius))
                .when_some(over.filter(|_| !here), |d, over| d.hover(move |d| d.bg(hsla(over))))
                .child(file_icons::icon(&IconKey::Path(place.path.clone()), place.icon, hsla(ink), k, window, cx))
                .child(div().flex_1().min_w_0().truncate().child(place.label.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.go(to.clone(), window, cx)))
        });
        div()
            .id("file-dialog-places")
            .w(px(150. * k))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(1.))
            .children(rows)
    }

    /// What stands in the way, over the buttons: a file to replace, a problem,
    /// or the name of a new folder.
    fn notice(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let row = || div().flex().flex_none().items_center().gap(px(8.));
        if let Some(path) = &self.replace {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let alert = Alert::new(Tone::Warning, format!("“{name}” is already there. Replace it?"));
            let yes = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                if let Some(path) = this.replace.take() {
                    this.finish(path, cx);
                }
            };
            let no = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.replace = None;
                window.focus(&this.focus, cx);
                cx.notify();
            };
            let row = row()
                .debug_selector(|| "file:exists".into())
                .child(div().flex_1().min_w_0().child(alert))
                .child(self.button("file:replace", |id| PushButton::new(id, "Replace").tone(Tone::Warning), yes, cx))
                .child(self.button("file:keep", |id| PushButton::new(id, "Keep"), no, cx));
            return Some(row.into_any_element());
        }
        if let Some(problem) = &self.problem {
            let alert = Alert::new(Tone::Danger, problem.clone());
            return Some(row().debug_selector(|| "file:problem".into()).child(alert).into_any_element());
        }
        let input = self.making.as_ref()?;
        let field = div().flex_1().min_w_0().debug_selector(|| "file:folder-name".into());
        let row = row()
            .child(field.child(LineEdit::new("file-dialog-folder-name", input)))
            .child(self.button("file:make", |id| PushButton::new(id, "Create"), Self::make_folder, cx));
        Some(row.into_any_element())
    }
}

impl Render for FileDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let k = style.font_scale;
        let side = file_icons::side(k, window);
        if file_icons::NATIVE && self.icon_side != side {
            self.read_icons(side, cx);
        }
        let mode = self.options.mode;
        let muted = hsla(paint::muted(&style, State::NORMAL));
        let ink = hsla(style.active.button_text);
        let handle = cx.entity().downgrade();
        let up = ToolButton::new("file-dialog-up", "Up")
            .auto_raise()
            .disabled(self.dir.parent().is_none())
            .icon(icons::element(&Arc::from(UP), 16.0 * k, ink))
            .on_click(move |window, cx| {
                let _ = handle.update(cx, |this, cx| this.up(window, cx));
            });
        let field = |selector: &'static str, edit: LineEdit| {
            div().flex_1().min_w_0().debug_selector(move || selector.into()).child(edit)
        };
        let mut top = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .child(div().debug_selector(|| "file:up".into()).child(up))
            .child(field("file:path", LineEdit::new("file-dialog-path", &self.path)));
        if mode != FileMode::Open {
            top = top.child(self.button(
                "file:new-folder",
                |id| PushButton::new(id, "New Folder"),
                Self::toggle_making,
                cx,
            ));
        }
        let empty = self.shown.borrow().is_empty().then(|| {
            let text = match (self.entries.is_empty(), mode) {
                (true, _) => "This folder is empty.".to_string(),
                (_, FileMode::Folder) => "No folders in here.".into(),
                _ => format!("No {} in here.", self.options.kinds),
            };
            div()
                .absolute()
                .top(px(48. * k))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .text_color(muted)
                .child(text)
        });
        let middle = div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .child(self.places(&style, window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .debug_selector(|| "file:list".into())
                    .child(self.list.clone())
                    .children(empty),
            );
        let named = (mode != FileMode::Folder).then(|| {
            let mut row = div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .child(div().text_color(muted).child("File name"))
                .child(field("file:name", LineEdit::new("file-dialog-name", &self.name)));
            if !self.options.extensions.is_empty() {
                let handle = cx.entity().downgrade();
                let all = CheckBox::new("file-dialog-all").label("All files").checked(self.all).on_change(
                    move |state, _, cx| {
                        let _ = handle.update(cx, |this, cx| {
                            this.all = state == CheckState::Checked;
                            this.show(cx);
                        });
                    },
                );
                row = row.child(div().flex_none().debug_selector(|| "file:all".into()).child(all));
            }
            row
        });
        let accept = self.options.accept.clone();
        let buttons = div()
            .flex()
            .flex_none()
            .gap(px(8.))
            .child(self.button("file:system", |id| PushButton::new(id, "System Dialog…").flat(), Self::ask_system, cx))
            .child(div().flex_1())
            .child(self.button("file:accept", |id| PushButton::new(id, accept).default_button(), Self::accept, cx))
            .child(self.button("file:cancel", |id| PushButton::new(id, "Cancel"), |this, _, cx| this.cancel(cx), cx));
        let handle = cx.entity().downgrade();
        let body = DialogFrame::new(self.options.title.clone())
            .width(px(760. * k))
            .height(px(520. * k))
            .selector("file-dialog")
            .on_close(move |_, cx| {
                let _ = handle.update(cx, |this, cx| this.cancel(cx));
            })
            .child(top)
            .child(middle)
            .children(named)
            .children(self.notice(cx))
            .child(buttons);
        overlay(body, window, cx)
            .key_context("LaceFileDialog")
            .on_key_down(cx.listener(|this, ev, window, cx| this.key(ev, window, cx)))
    }
}

/// The first column: the entry's icon and its name.
fn name_cell(rows: Rc<RefCell<Vec<Entry>>>) -> Delegate {
    Delegate::custom(move |cell, window, cx| {
        let k = cell.style.font_scale;
        let rows = rows.borrow();
        let Some(entry) = rows.get(cell.node) else { return div().into_any_element() };
        let s = State { selected: cell.selected, ..State::NORMAL };
        let (_, ink) = rules::item_row(cell.style, s);
        let (svg, tint) = match (entry.folder, cell.selected) {
            (true, false) => (FOLDER, cell.style.active.accent),
            (true, true) => (FOLDER, ink),
            (false, _) => (FILE, ink),
        };
        let selector = format!("file:entry:{}", entry.name);
        div()
            .flex()
            .items_center()
            .gap(px(6. * k))
            .debug_selector(move || selector)
            .child(file_icons::icon(&entry.icon, svg, hsla(tint), k, window, cx))
            .child(div().flex_1().min_w_0().truncate().child(entry.name.clone()))
            .into_any_element()
    })
}

/// A path as typed: without the quotes a copied one comes in.
fn typed_path(text: &str) -> PathBuf {
    PathBuf::from(text.trim().trim_matches('"'))
}

/// Whether the filter lets `entry` through.
fn listed(entry: &Entry, extensions: &[String], only_folders: bool) -> bool {
    if entry.folder {
        return true;
    }
    let name = entry.name.to_lowercase();
    !only_folders && (extensions.is_empty() || extensions.iter().any(|e| name.ends_with(&format!(".{e}"))))
}

/// The order of the list: folders first, then by the column clicked.
fn compare(a: &Entry, b: &Entry, (column, ascending): (usize, bool)) -> Ordering {
    let names = || natural(&a.name.to_lowercase(), &b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name));
    let by = match column {
        1 => a.changed.cmp(&b.changed).then_with(names),
        2 => a.size.cmp(&b.size).then_with(names),
        _ => names(),
    };
    b.folder.cmp(&a.folder).then(if ascending { by } else { by.reverse() })
}

/// Compare as people read: the digits in a name count as a number.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let digits = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        let (na, nb) = (digits(a), digits(b));
        if na > 0 && nb > 0 {
            let (x, y) = (a[..na].trim_start_matches('0'), b[..nb].trim_start_matches('0'));
            let by = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if by != Ordering::Equal {
                return by;
            }
            (a, b) = (&a[na..], &b[nb..]);
            continue;
        }
        match (a.chars().next(), b.chars().next()) {
            (Some(x), Some(y)) if x == y => (a, b) = (&a[x.len_utf8()..], &b[y.len_utf8()..]),
            (x, y) => return x.cmp(&y),
        }
    }
}

fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut size = bytes as f64 / 1024.0;
    let mut unit = 0;
    while size >= 1000.0 && unit + 1 < UNITS.len() {
        size /= 1024.0;
        unit += 1;
    }
    if size < 10.0 { format!("{size:.1} {}", UNITS[unit]) } else { format!("{size:.0} {}", UNITS[unit]) }
}

fn changed_text(at: SystemTime, zone: &jiff::tz::TimeZone) -> String {
    jiff::Timestamp::try_from(at)
        .map(|t| t.to_zoned_datetime(zone.clone()).strftime("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

/// What is in folder `dir`, without what the system hides.
fn list_folder(dir: &Path) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    for found in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let Ok(found) = found else { continue };
        let Ok(mut about) = found.metadata() else { continue };
        if hidden(&found, &about) {
            continue;
        }
        if about.file_type().is_symlink()
            && let Ok(target) = std::fs::metadata(found.path())
        {
            about = target;
        }
        let folder = about.is_dir();
        out.push(Entry {
            icon: IconKey::of(&found.path(), folder, folder && own_icon(&about)),
            name: found.file_name().to_string_lossy().into_owned(),
            folder,
            size: about.len(),
            changed: about.modified().ok(),
        });
    }
    Ok(out)
}

#[cfg(windows)]
fn hidden(_: &std::fs::DirEntry, about: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const HIDDEN: u32 = 0x2;
    about.file_attributes() & HIDDEN != 0
}

#[cfg(not(windows))]
fn hidden(found: &std::fs::DirEntry, _: &std::fs::Metadata) -> bool {
    found.file_name().to_string_lossy().starts_with('.')
}

/// Whether a folder may have an icon of its own: Windows marks one that has
/// as read-only or the system's.
#[cfg(windows)]
fn own_icon(about: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const READ_ONLY: u32 = 0x1;
    const SYSTEM: u32 = 0x4;
    about.file_attributes() & (READ_ONLY | SYSTEM) != 0
}

#[cfg(not(windows))]
fn own_icon(_: &std::fs::Metadata) -> bool {
    false
}

/// The folders on the left: the person's own, then the drives.
fn places() -> Vec<Place> {
    let own = [
        ("Home", HOME, dirs::home_dir()),
        ("Desktop", DESKTOP, dirs::desktop_dir()),
        ("Documents", FILE, dirs::document_dir()),
        ("Downloads", DOWNLOADS, dirs::download_dir()),
    ];
    let mut out: Vec<Place> = own
        .into_iter()
        .filter_map(|(label, icon, path)| Some(Place { label: label.into(), icon, path: path.filter(|p| p.is_dir())? }))
        .collect();
    out.extend(drives());
    out
}

#[cfg(windows)]
fn drives() -> Vec<Place> {
    ('A'..='Z')
        .map(|letter| (letter, PathBuf::from(format!("{letter}:\\"))))
        .filter(|(_, path)| path.is_dir())
        .map(|(letter, path)| Place { label: format!("Drive {letter}:"), icon: DRIVE, path })
        .collect()
}

#[cfg(not(windows))]
fn drives() -> Vec<Place> {
    let mut out = vec![Place { label: "Computer".into(), icon: DRIVE, path: "/".into() }];
    #[cfg(target_os = "macos")]
    if let Ok(volumes) = std::fs::read_dir("/Volumes") {
        out.extend(volumes.flatten().map(|v| Place {
            label: v.file_name().to_string_lossy().into_owned(),
            icon: DRIVE,
            path: v.path(),
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use gpui_kit::gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Point, PromptLevel, WindowHandle};
    use gpui_kit::{TestAppContext, VisualTestContext};

    use super::super::{init, pick_path};
    use super::*;
    use crate::controls::TitleBar;

    fn entry(name: &str, folder: bool, size: u64) -> Entry {
        Entry { name: name.into(), folder, size, changed: None, icon: IconKey::Folder }
    }

    #[test]
    fn folders_come_first_and_numbers_in_names_count() {
        let mut all = [entry("b10.json", false, 1), entry("B9.json", false, 2), entry("z", true, 0), entry("a", false, 9)];
        let names = |all: &[Entry]| all.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        all.sort_by(|a, b| compare(a, b, (0, true)));
        assert_eq!(names(&all), ["z", "a", "B9.json", "b10.json"]);
        all.sort_by(|a, b| compare(a, b, (2, false)));
        assert_eq!(names(&all), ["z", "a", "B9.json", "b10.json"], "largest first");
        assert_eq!(natural("a007", "a7"), Ordering::Equal);
    }

    #[test]
    fn a_filter_keeps_folders_and_its_files() {
        let only = ["json".to_string()];
        assert!(listed(&entry("x.JSON", false, 0), &only, false));
        assert!(!listed(&entry("xjson", false, 0), &only, false));
        assert!(listed(&entry("sub", true, 0), &only, false));
        assert!(!listed(&entry("x.json", false, 0), &[], true), "a folder is asked for");
    }

    #[test]
    fn sizes_read_as_people_say_them() {
        assert_eq!([0, 1023, 1536, 20_480, 5 << 20].map(size_text), ["0 B", "1023 B", "1.5 KB", "20 KB", "5.0 MB"]);
    }

    /// A folder of its own for one test, with `files` in it.
    fn scratch(name: &str, files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lace-dialog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for f in files {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        dir
    }

    /// A window with a title bar of its own.
    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(TitleBar::new("host").modified(true))
        }
    }

    type Answer = Rc<RefCell<Option<Option<PathBuf>>>>;

    fn host(cx: &mut TestAppContext) -> VisualTestContext {
        cx.update(|cx| {
            gpui_kit::init(cx);
            assert!(crate::style::install_preset("dracula", cx));
            init(cx);
        });
        let window: WindowHandle<Host> = cx.add_window(|_, _| Host);
        let vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();
        vcx
    }

    fn ask(cx: &mut VisualTestContext, options: FileDialogOptions) -> Answer {
        let answer = Answer::default();
        let told = answer.clone();
        cx.update(|window, cx| {
            let chosen = pick_path(options, window, cx);
            cx.spawn(async move |_| *told.borrow_mut() = Some(chosen.await)).detach();
        });
        draw(cx);
        answer
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }

    fn center(cx: &mut VisualTestContext, selector: &str) -> Point<gpui_kit::gpui::Pixels> {
        let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
        cx.debug_bounds(selector).unwrap_or_else(|| panic!("nothing drawn as {selector}")).center()
    }

    fn click(cx: &mut VisualTestContext, selector: &str) {
        let at = center(cx, selector);
        cx.simulate_click(at, Modifiers::none());
        draw(cx);
    }

    fn double_click(cx: &mut VisualTestContext, selector: &str) {
        let position = center(cx, selector);
        for click_count in [1, 2] {
            let modifiers = Modifiers::none();
            cx.simulate_event(MouseDownEvent { position, modifiers, button: MouseButton::Left, click_count, first_mouse: false });
            cx.simulate_event(MouseUpEvent { position, modifiers, button: MouseButton::Left, click_count });
        }
        draw(cx);
    }

    #[gpui_kit::test]
    fn a_file_is_opened_from_the_folder_shown(cx: &mut TestAppContext) {
        let dir = scratch("open", &["b.json", "a.json", "note.txt"]);
        std::fs::write(dir.join("sub").join("deep.json"), "x").unwrap();
        let cx = &mut host(cx);
        let options = FileDialogOptions::open("Open").dir(&dir).filter("sessions", ["json"]);
        let answer = ask(cx, options.clone());
        assert!(cx.debug_bounds("file:entry:note.txt").is_none(), "not one of them");
        click(cx, "file:all");
        assert!(cx.debug_bounds("file:entry:note.txt").is_some());

        // Into a folder and back up, then a file with a double-click.
        double_click(cx, "file:entry:sub");
        assert!(cx.debug_bounds("file:entry:deep.json").is_some());
        click(cx, "file:up");
        double_click(cx, "file:entry:a.json");
        assert_eq!(*answer.borrow(), Some(Some(dir.join("a.json"))));
        assert!(cx.debug_bounds("file-dialog").is_none(), "closed");

        // With the keyboard: down to the folder, down to the first file.
        let answer = ask(cx, options.clone());
        cx.simulate_keystrokes("down down enter");
        draw(cx);
        assert_eq!(*answer.borrow(), Some(Some(dir.join("a.json"))));

        // A name there is no file of is said, Esc gives nothing.
        let answer = ask(cx, options);
        cx.simulate_keystrokes("tab");
        draw(cx);
        cx.simulate_input("gone.json");
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert!(cx.debug_bounds("file:problem").is_some());
        assert_eq!(*answer.borrow(), None);
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(*answer.borrow(), Some(None));
        let answer = ask(cx, FileDialogOptions::open("Open").dir(&dir));
        click(cx, "dialog:close");
        assert_eq!(*answer.borrow(), Some(None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui_kit::test]
    fn saving_adds_the_extension_and_asks_before_it_replaces(cx: &mut TestAppContext) {
        let dir = scratch("save", &["old.json"]);
        let cx = &mut host(cx);
        let options = FileDialogOptions::save("Save As").dir(&dir).name("old.json").filter("sessions", ["json"]);
        let answer = ask(cx, options.clone());
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(*answer.borrow(), None, "it asks first");
        click(cx, "file:keep");
        assert!(cx.debug_bounds("file:exists").is_none());
        click(cx, "file:accept");
        click(cx, "file:replace");
        assert_eq!(*answer.borrow(), Some(Some(dir.join("old.json"))));

        // The suggested name is selected: typing replaces it.
        let answer = ask(cx, options.clone());
        cx.simulate_input("new");
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(*answer.borrow(), Some(Some(dir.join("new.json"))));

        // Into a folder made there.
        let answer = ask(cx, options);
        click(cx, "file:new-folder");
        cx.simulate_input("made");
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert!(dir.join("made").is_dir());
        click(cx, "file:accept");
        assert_eq!(*answer.borrow(), Some(Some(dir.join("made").join("old.json"))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui_kit::test]
    fn a_folder_is_the_one_selected_or_the_one_shown(cx: &mut TestAppContext) {
        let dir = scratch("folder", &["a.json"]);
        let cx = &mut host(cx);
        let answer = ask(cx, FileDialogOptions::folder("Folder").dir(&dir));
        assert!(cx.debug_bounds("file:entry:a.json").is_none());
        click(cx, "file:accept");
        assert_eq!(*answer.borrow(), Some(Some(dir.clone())));
        let answer = ask(cx, FileDialogOptions::folder("Folder").dir(&dir));
        click(cx, "file:entry:sub");
        click(cx, "file:accept");
        assert_eq!(*answer.borrow(), Some(Some(dir.join("sub"))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui_kit::test]
    fn a_prompt_is_answered_by_mouse_and_keyboard_and_leaves_the_title_bar_free(cx: &mut TestAppContext) {
        let cx = &mut host(cx);
        let ask = |cx: &mut VisualTestContext| {
            let told = Rc::new(RefCell::new(None));
            let answer = told.clone();
            cx.update(|window, cx| {
                let answers = ["Save", "Don't Save", "Cancel"];
                let rx = window.prompt(PromptLevel::Warning, "Save it?", Some("Or lose it."), &answers, cx);
                cx.spawn(async move |_| *answer.borrow_mut() = rx.await.ok()).detach();
            });
            draw(cx);
            told
        };
        let told = ask(cx);
        let (bar, body) = (cx.debug_bounds("title-bar").unwrap(), cx.debug_bounds("prompt").unwrap());
        assert!(body.top() >= bar.bottom());
        click(cx, "prompt:Don't Save");
        assert_eq!(*told.borrow(), Some(1));
        let told = ask(cx);
        click(cx, "dialog:close");
        assert_eq!(*told.borrow(), Some(2), "as Cancel");
        for (keys, want) in [("enter", 0), ("escape", 2), ("tab enter", 1), ("shift-tab enter", 2), ("left left enter", 1)] {
            let told = ask(cx);
            cx.simulate_keystrokes(keys);
            draw(cx);
            assert_eq!(*told.borrow(), Some(want), "{keys}");
        }
    }
}

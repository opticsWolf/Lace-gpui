//! A `QMenu`: a popup of items, separators and section headers whose
//! submenus fan out beside the item that opens them.
//!
//! The menu is *controlled*: the app keeps its [`MenuNav`] (which item is
//! current at each level, which submenus are open), hands it to [`Menu`]
//! each frame, and updates it from the menu's callbacks and its own keys.
//! `MenuNav` does the bookkeeping (Up and Down past separators and greyed
//! items, Right and Enter into a submenu, Left out of one), and
//! [`MenuHover`] decides *when* a submenu opens or closes under the pointer:
//! a moment after it rests on an item, but not while it is on its way into
//! the open submenu. The app only runs the timer it asks for. A click opens
//! one at once ([`MenuNav::open`]).
//!
//! ```ignore
//! let entries = vec![
//!     MenuEntry::action(MenuAction::new("Undo").icon_named("undo", cx).shortcut("Ctrl+Z")),
//!     MenuEntry::action(MenuAction::new("Weld").tooltip("Merge vertices closer than a threshold.")),
//!     MenuEntry::Separator,
//!     MenuEntry::submenu(MenuAction::new("Themes"), themes),
//! ];
//! Menu::new("menu", entries, self.nav.clone())
//!     .on_hover(cx.listener(|this, path: &[usize], window, cx| {
//!         let wait = this.hover.enter(&mut this.nav, path);
//!         this.wait(wait, window, cx);
//!         cx.notify();
//!     }))
//!     .on_activate(cx.listener(|this, path: &[usize], window, cx| this.activate(path, window, cx)))
//!
//! fn wait(&mut self, wait: Option<MenuWait>, window: &mut Window, cx: &mut Context<Self>) {
//!     let Some(wait) = wait else { return };
//!     cx.spawn_in(window, async move |this, cx| {
//!         cx.background_executor().timer(wait.after()).await;
//!         this.update_in(cx, |this, window, cx| {
//!             let x = window.mouse_position().x;
//!             let again = this.hover.settle(&mut this.nav, &this.entries, wait, x);
//!             this.wait(again, window, cx);
//!             cx.notify();
//!         })
//!     })
//!     .detach();
//! }
//! ```

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::gpui::{
    canvas, deferred, div, point, prelude::FluentBuilder, px, AnyElement, App, Bounds, Display, Edges, Element, ElementId,
    GlobalElementId, InspectorElementId, InteractiveElement, IntoElement, LayoutId, MouseButton, ParentElement,
    Pixels, Position, RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Style, Styled, Window,
};

use super::button::Icon;
use super::chrome::Scrollbar;
use super::container::{menu_section, menu_section_width, menu_separator, popup_panel, MenuItem};
use super::interaction::child_id;
use crate::style::{hsla, ActiveStyle, LaceStyle, State};

/// How long the pointer rests on an item before its submenu opens, in the
/// place of another's if one is open.
pub const SUBMENU_OPEN_DELAY: Duration = Duration::from_millis(150);
/// How long it rests on another item before the submenu open beside it
/// closes, in an app that does not use [`MenuHover`].
#[deprecated(since = "0.5.8", note = "`MenuHover` times submenus, and sees a pointer on its way into one")]
pub const SUBMENU_CLOSE_DELAY: Duration = Duration::from_millis(400);
/// How often a pointer that may be on its way into an open submenu is looked
/// at: the submenu stays until the pointer has paused for this long.
const SUBMENU_PAUSE: Duration = Duration::from_millis(50);
/// How far the pointer moves sideways in that time, px, to be on its way
/// there and not resting on the item it crosses.
const SUBMENU_TRAVEL: f32 = 3.0;

/// Whether a menu item can be checked, and how.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Check {
    /// Not checkable.
    #[default]
    None,
    /// Checkable, with a tick while on.
    Check(bool),
    /// One of an exclusive group, with a dot while on.
    Radio(bool),
}

/// What a menu item shows: label, icon, shortcut, check state.
#[derive(Clone, Default)]
pub struct MenuAction {
    /// The text.
    pub label: SharedString,
    /// The icon in the leading column. In a menu where a checkable item has
    /// one, the check marks get a column of their own before the icons.
    pub icon: Option<Icon>,
    /// Right-aligned text: a shortcut, or any short hint.
    pub shortcut: Option<SharedString>,
    /// Whether, and how, it is checked.
    pub check: Check,
    /// Greyed out: never current, never run.
    pub disabled: bool,
    /// A debug selector for tests.
    pub selector: Option<SharedString>,
    /// What it does, shown beside the menu while the pointer rests on it.
    pub tooltip: Option<SharedString>,
}

impl MenuAction {
    /// An item labelled `label`.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), ..Self::default() }
    }

    /// An icon, built for the item's text colour.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The registered icon `name` ([`crate::icons`]), if there is one.
    pub fn icon_named(mut self, name: &str, cx: &App) -> Self {
        if let Some(icon) = crate::icons::named(name, cx) {
            self.icon = Some(icon);
        }
        self
    }

    /// Right-aligned text.
    pub fn shortcut(mut self, s: impl Into<SharedString>) -> Self {
        self.shortcut = Some(s.into());
        self
    }

    /// Checkable, ticked while `on`.
    pub fn checked(mut self, on: bool) -> Self {
        self.check = Check::Check(on);
        self
    }

    /// Exclusive, dotted while `on`.
    pub fn radio(mut self, on: bool) -> Self {
        self.check = Check::Radio(on);
        self
    }

    /// Greyed out.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// A debug selector for tests.
    pub fn selector(mut self, s: impl Into<SharedString>) -> Self {
        self.selector = Some(s.into());
        self
    }

    /// A tooltip, shown after the usual delay while the pointer rests on the
    /// item, greyed out or not. It is placed beside the menu (below the item
    /// for a submenu's, or where the window has no room beside), never over
    /// the item, and takes no clicks or focus. The keyboard's current item
    /// does not show it, and a key press hides it. Empty text is no tooltip.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into()).filter(|t| !t.is_empty());
        self
    }
}

/// One row of a menu.
#[derive(Clone)]
pub enum MenuEntry {
    /// An item that runs something.
    Action(MenuAction),
    /// An item that opens a submenu of these entries.
    Submenu(MenuAction, Vec<MenuEntry>),
    /// A line.
    Separator,
    /// A section header: a muted title and a line.
    Section(SharedString),
    /// A row holding a widget (Qt's `QWidgetAction`): a slider, say. The
    /// keyboard passes over it; the pointer works it.
    Widget(MenuWidget),
}

type MenuWidgetBuilder = dyn Fn(&mut Window, &mut App) -> AnyElement;

/// The widget of a [`MenuEntry::Widget`] row, built afresh each frame.
#[derive(Clone)]
pub struct MenuWidget {
    width: f32,
    build: Rc<MenuWidgetBuilder>,
}

impl MenuWidget {
    /// A row *width* px wide (the panel grows to it) holding what *build*
    /// returns.
    pub fn new(width: f32, build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> Self {
        Self { width, build: Rc::new(build) }
    }
}

impl MenuEntry {
    /// A widget row.
    pub fn widget(width: f32, build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> Self {
        Self::Widget(MenuWidget::new(width, build))
    }

    /// An item.
    pub fn action(action: MenuAction) -> Self {
        Self::Action(action)
    }

    /// A submenu.
    pub fn submenu(action: MenuAction, entries: Vec<MenuEntry>) -> Self {
        Self::Submenu(action, entries)
    }

    /// A section header.
    pub fn section(title: impl Into<SharedString>) -> Self {
        Self::Section(title.into())
    }

    /// Its item, unless it is a separator or a header.
    pub fn item(&self) -> Option<&MenuAction> {
        match self {
            Self::Action(a) | Self::Submenu(a, _) => Some(a),
            _ => None,
        }
    }

    /// Whether it can be current: an item, not greyed out.
    pub fn selectable(&self) -> bool {
        self.item().is_some_and(|a| !a.disabled)
    }

    /// Its submenu's entries.
    pub fn children(&self) -> Option<&[MenuEntry]> {
        match self {
            Self::Submenu(_, c) => Some(c),
            _ => None,
        }
    }
}

/// The entry at `path` (an index per level) under `root`.
pub fn entry_at<'a>(root: &'a [MenuEntry], path: &[usize]) -> Option<&'a MenuEntry> {
    let (last, outer) = path.split_last()?;
    let mut level = root;
    for &i in outer {
        level = level.get(i)?.children()?;
    }
    level.get(*last)
}

/// What [`MenuNav::activate`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Activation {
    /// Opened the current item's submenu.
    Opened,
    /// The current item is to run: its path.
    Run(Vec<usize>),
    /// Nothing (no current item, or a greyed-out one).
    Nothing,
}

/// Where a menu is: the submenus open, and the current item at each level.
///
/// Level 0 is the menu itself; level *n* + 1 is the submenu opened from
/// item `open[n]` of level *n*. The keyboard works on the last level.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuNav {
    open: Vec<usize>,
    current: Vec<Option<usize>>,
}

impl MenuNav {
    /// A menu with nothing current.
    pub fn new() -> Self {
        Self { open: Vec::new(), current: vec![None] }
    }

    /// A menu with its first selectable item current (as the keyboard opens
    /// one).
    pub fn first(root: &[MenuEntry]) -> Self {
        Self { open: Vec::new(), current: vec![first_selectable(root)] }
    }

    /// How many panels are open: 1 is the menu alone.
    pub fn depth(&self) -> usize {
        self.current.len().max(1)
    }

    /// The submenus open, by their item's index in the level above.
    pub fn opened(&self) -> &[usize] {
        &self.open
    }

    /// The current item at `level`.
    pub fn current(&self, level: usize) -> Option<usize> {
        self.current.get(level).copied().flatten()
    }

    /// The path of the last level's current item.
    pub fn current_path(&self) -> Option<Vec<usize>> {
        let last = self.current(self.depth() - 1)?;
        let mut path = self.open.clone();
        path.push(last);
        Some(path)
    }

    /// The entries of `level` (the menu's own at 0).
    pub fn level<'a>(&self, root: &'a [MenuEntry], level: usize) -> Option<&'a [MenuEntry]> {
        let mut entries = root;
        for &i in self.open.get(..level)? {
            entries = entries.get(i)?.children()?;
        }
        Some(entries)
    }

    /// Move the last level's current item by `by` selectable items,
    /// wrapping (Up: -1, Down: 1).
    pub fn step(&mut self, root: &[MenuEntry], by: isize) {
        let level = self.depth() - 1;
        let Some(entries) = self.level(root, level) else { return };
        let n = entries.len() as isize;
        if n == 0 {
            return;
        }
        let from = match self.current(level) {
            Some(i) => i as isize,
            // Nothing current: Down takes the first, Up the last.
            None if by > 0 => -1,
            None => n,
        };
        let next = (1..=n)
            .map(|k| (from + by.signum() * k).rem_euclid(n) as usize)
            .find(|&i| entries[i].selectable());
        if let Some(i) = next {
            self.set_current(level, Some(i));
        }
    }

    /// The pointer is on the item at `path`: it becomes current at its
    /// level, and the items its submenu was opened from at theirs (the
    /// pointer may have crossed others on its way). Submenus stay as they
    /// are until [`settle`](Self::settle). False if nothing changed.
    pub fn hover(&mut self, path: &[usize]) -> bool {
        let Some((_, outer)) = path.split_last() else { return false };
        // Only an item of an open panel can be under the pointer.
        if outer.len() >= self.depth() || !self.open.starts_with(outer) {
            return false;
        }
        let before = self.current.clone();
        for (level, &i) in path.iter().enumerate() {
            self.set_current(level, Some(i));
        }
        self.current != before
    }

    /// How long the pointer rests on the item at `path` before
    /// [`settle`](Self::settle): longer when that closes another item's
    /// submenu than when it only opens its own.
    #[deprecated(since = "0.5.8", note = "`MenuHover` times submenus, and sees a pointer on its way into one")]
    #[allow(deprecated)]
    pub fn settle_delay(&self, path: &[usize]) -> Duration {
        if self.closes_another(path) { SUBMENU_CLOSE_DELAY } else { SUBMENU_OPEN_DELAY }
    }

    /// Whether settling on the item at `path` closes another item's submenu.
    fn closes_another(&self, path: &[usize]) -> bool {
        let level = path.len().saturating_sub(1);
        self.open.get(level).is_some_and(|open| path.last() != Some(open))
    }

    /// The pointer rested on the item at `path`: close the submenus below
    /// its level, and open its own if it has one. False if it is no longer
    /// current (the pointer moved on).
    pub fn settle(&mut self, root: &[MenuEntry], path: &[usize]) -> bool {
        let Some((&i, outer)) = path.split_last() else { return false };
        let level = outer.len();
        if !self.open.starts_with(outer) || self.current(level) != Some(i) {
            return false;
        }
        if self.open.get(level) == Some(&i) {
            return true;
        }
        self.truncate(level);
        if entry_at(root, path).is_some_and(|e| e.selectable() && e.children().is_some()) {
            self.open.push(i);
            self.current.push(None);
        }
        true
    }

    /// Make the item at `path` current and open its submenu, if it has one
    /// (a click on it).
    pub fn open(&mut self, root: &[MenuEntry], path: &[usize]) -> bool {
        let Some((&i, outer)) = path.split_last() else { return false };
        if outer.len() >= self.depth() || !self.open.starts_with(outer) {
            return false;
        }
        self.set_current(outer.len(), Some(i));
        self.settle(root, path)
    }

    /// Right (or Enter on a submenu item): open the current item's
    /// submenu and make its first item current.
    pub fn enter(&mut self, root: &[MenuEntry]) -> bool {
        let Some(path) = self.current_path() else { return false };
        let Some(children) = entry_at(root, &path).filter(|e| e.selectable()).and_then(|e| e.children()) else {
            return false;
        };
        let level = path.len() - 1;
        self.truncate(level);
        self.open.push(path[level]);
        self.current.push(first_selectable(children));
        true
    }

    /// Left (or Esc in a submenu): close the last submenu. False at the
    /// menu itself.
    pub fn back(&mut self) -> bool {
        if self.open.is_empty() {
            return false;
        }
        self.truncate(self.depth() - 2);
        true
    }

    /// Enter: open the current item's submenu, or say which item to run.
    pub fn activate(&mut self, root: &[MenuEntry]) -> Activation {
        let Some(path) = self.current_path() else { return Activation::Nothing };
        match entry_at(root, &path) {
            Some(e) if !e.selectable() => Activation::Nothing,
            Some(MenuEntry::Submenu(..)) => {
                self.enter(root);
                Activation::Opened
            }
            Some(MenuEntry::Action(_)) => Activation::Run(path),
            _ => Activation::Nothing,
        }
    }

    fn set_current(&mut self, level: usize, i: Option<usize>) {
        if let Some(c) = self.current.get_mut(level) {
            *c = i;
        }
    }

    /// Keep levels up to `level`, closing the submenus below it.
    fn truncate(&mut self, level: usize) {
        self.open.truncate(level);
        self.current.truncate(level + 1);
    }
}

/// When submenus open and close under the pointer (see the module docs).
///
/// The item under the pointer is current at once. Its submenu opens, in the
/// place of another's, once the pointer has rested on it for
/// [`SUBMENU_OPEN_DELAY`]. The way to an open submenu's lower items leads
/// over its parent's next ones, so a pointer still moving sideways then keeps
/// it open until it pauses.
///
/// Keep one beside the [`MenuNav`]. [`enter`](Self::enter) and
/// [`settle`](Self::settle) return a [`MenuWait`]: hand it back to `settle`
/// after its time.
#[derive(Clone, Debug, Default)]
pub struct MenuHover {
    /// How often the pointer has moved to another item: a wait from before a
    /// later move does nothing.
    moves: usize,
    /// Where the pointer was when last looked at (px, across), since it moved
    /// to this item.
    x: Option<Pixels>,
}

/// A look at the pointer to take after a while ([`MenuHover::settle`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuWait {
    after: Duration,
    moves: usize,
    path: Vec<usize>,
}

impl MenuWait {
    /// How long from now.
    pub fn after(&self) -> Duration {
        self.after
    }
}

impl MenuHover {
    /// The pointer entered the item at `path` ([`Menu::on_hover`]): it becomes
    /// current. `None` if it already was.
    pub fn enter(&mut self, nav: &mut MenuNav, path: &[usize]) -> Option<MenuWait> {
        if !nav.hover(path) {
            return None;
        }
        self.cancel();
        // The first look at a pointer that may be travelling comes a pause
        // early, so one at rest waits no longer for it.
        let early = if nav.closes_another(path) { SUBMENU_PAUSE } else { Duration::ZERO };
        Some(self.wait(path.to_vec(), SUBMENU_OPEN_DELAY.saturating_sub(early)))
    }

    /// The time of `wait` is up, with the pointer at `x` (px, across; the
    /// window's `mouse_position`): open and close submenus, or say how long
    /// to wait again for a pointer on its way into the open one.
    pub fn settle(&mut self, nav: &mut MenuNav, root: &[MenuEntry], wait: MenuWait, x: Pixels) -> Option<MenuWait> {
        if wait.moves != self.moves {
            return None;
        }
        if nav.closes_another(&wait.path) && self.travels(x) {
            return Some(self.wait(wait.path, SUBMENU_PAUSE));
        }
        nav.settle(root, &wait.path);
        None
    }

    /// Forget the pointer's rest: call it when the menu opens, or its entries
    /// become others, so that a wait from before does nothing.
    pub fn cancel(&mut self) {
        self.moves = self.moves.wrapping_add(1);
        self.x = None;
    }

    fn wait(&self, path: Vec<usize>, after: Duration) -> MenuWait {
        MenuWait { after, moves: self.moves, path }
    }

    /// Whether the pointer, now at `x`, has moved sideways since the last
    /// look (or this is the first).
    fn travels(&mut self, x: Pixels) -> bool {
        self.x.replace(x).is_none_or(|last| f32::from(x - last).abs() >= SUBMENU_TRAVEL)
    }
}

fn first_selectable(entries: &[MenuEntry]) -> Option<usize> {
    entries.iter().position(MenuEntry::selectable)
}

/// A path handler: the item's index at each level.
type PathHandler = Rc<dyn Fn(&[usize], &mut Window, &mut App)>;

/// How far a submenu overlaps its parent's edge, px.
const OVERLAP: f32 = 1.0;
/// A panel's border and vertical padding: a submenu's first item lines up
/// with the item that opened it, px.
const PANEL_TOP: f32 = 4.0;
/// Room left between a submenu and the window's edges, px.
const MARGIN: f32 = 4.0;

/// A `QMenu` with fan-out submenus (see the module docs).
///
/// It draws the menu's own panel where its parent puts it; submenus are
/// drawn above everything, beside their item: right of the panel, or left
/// of it where the window has no room on the right.
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    entries: Rc<Vec<MenuEntry>>,
    nav: MenuNav,
    header: Option<AnyElement>,
    title: Option<SharedString>,
    empty: Option<SharedString>,
    min_width: f32,
    width: Option<f32>,
    max_height: Option<f32>,
    on_hover: Option<PathHandler>,
    on_activate: Option<PathHandler>,
}

impl Menu {
    /// A menu of `entries`, at `nav`.
    pub fn new(id: impl Into<ElementId>, entries: impl Into<Rc<Vec<MenuEntry>>>, nav: MenuNav) -> Self {
        Self {
            id: id.into(),
            entries: entries.into(),
            nav,
            header: None,
            title: None,
            empty: None,
            min_width: 160.0,
            width: None,
            max_height: None,
            on_hover: None,
            on_activate: None,
        }
    }

    /// Something above the menu's own items (a search field).
    pub fn header(mut self, el: impl IntoElement) -> Self {
        self.header = Some(el.into_any_element());
        self
    }

    /// A muted title above everything.
    pub fn title(mut self, t: impl Into<SharedString>) -> Self {
        self.title = Some(t.into());
        self
    }

    /// Muted text shown when the menu has no entries.
    pub fn empty_text(mut self, t: impl Into<SharedString>) -> Self {
        self.empty = Some(t.into());
        self
    }

    /// The least width of each panel, px (160 by default).
    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }

    /// The menu's own panel exactly `w` px wide, whatever its entries
    /// (a menu whose entries come and go keeps its width); submenus still
    /// fit theirs.
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// The tallest the menu's own list grows before it scrolls, px.
    /// Submenus scroll past the window's height.
    pub fn max_height(mut self, h: f32) -> Self {
        self.max_height = Some(h);
        self
    }

    /// Called with an item's path as the pointer enters it.
    pub fn on_hover(mut self, f: impl Fn(&[usize], &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Rc::new(f));
        self
    }

    /// Called with an item's path when it is clicked (a submenu item
    /// included: open it with [`MenuNav::open`]).
    pub fn on_activate(mut self, f: impl Fn(&[usize], &mut Window, &mut App) + 'static) -> Self {
        self.on_activate = Some(Rc::new(f));
        self
    }

    /// Width of a panel of `entries`, px.
    fn panel_width(&self, entries: &[MenuEntry], window: &mut Window, style: &LaceStyle) -> f32 {
        let marks = mark_column(entries);
        let widest = entries
            .iter()
            .map(|e| match e {
                MenuEntry::Action(a) => row("menu-row", a, false, marks).needed_width(window, style),
                MenuEntry::Submenu(a, _) => row("menu-row", a, true, marks).needed_width(window, style),
                MenuEntry::Section(t) => menu_section_width(t, window, style),
                MenuEntry::Widget(w) => w.width,
                MenuEntry::Separator => 0.0,
            })
            .fold(0.0, f32::max);
        // The panel's 1 px border, both sides.
        (widest + 2.0).max(self.min_width).ceil()
    }

    fn panel(
        &self,
        level: usize,
        prefix: &[usize],
        entries: &[MenuEntry],
        mut top: Option<(Option<SharedString>, Option<AnyElement>)>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let style = cx.lace().clone();
        let width = match (level, self.width) {
            (0, Some(w)) => w,
            _ => self.panel_width(entries, window, &style),
        };
        let max_h = match (level, self.max_height) {
            (0, Some(h)) => h,
            _ => f32::from(window.viewport_size().height) - 2.0 * MARGIN,
        };
        // Keep the current item in view as the keyboard moves it (only
        // when it moves, so the wheel can scroll freely).
        let scroll = window.use_keyed_state(child_id(&level_id(&self.id, level), "scroll"), cx, |_, _| ScrollHandle::new());
        let scroll = scroll.read(cx).clone();
        let last = window.use_keyed_state(child_id(&level_id(&self.id, level), "shown"), cx, |_, _| None::<usize>);
        let current = self.nav.current(level);
        if *last.read(cx) != current {
            last.update(cx, |l, _| *l = current);
            if let Some(i) = current {
                scroll.scroll_to_item(i);
            }
        }

        let mut list = div()
            .id(child_id(&level_id(&self.id, level), "list"))
            .flex()
            .flex_col()
            .max_h(px(max_h))
            .overflow_y_scroll()
            .track_scroll(&scroll);
        if entries.is_empty()
            && let Some(t) = self.empty.clone().filter(|_| level == 0)
        {
            let muted = hsla(crate::style::paint::muted(&style, State::NORMAL));
            list = list.child(div().px(px(8.)).py(px(3.)).text_color(muted).child(t));
        }
        let open_here = self.nav.opened().get(level).copied().filter(|_| self.nav.opened().starts_with(prefix));
        let marks = mark_column(entries);
        for (i, entry) in entries.iter().enumerate() {
            let mut path = prefix.to_vec();
            path.push(i);
            let el: AnyElement = match entry {
                MenuEntry::Separator => menu_separator(&style).into_any_element(),
                MenuEntry::Section(t) => menu_section(&style, t.clone()).into_any_element(),
                MenuEntry::Widget(w) => div()
                    .id(path_id(&self.id, &path))
                    .w_full()
                    // The pointer over it leaves the item rows: a submenu
                    // open beside one closes as it would over any other row.
                    .on_hover({
                        let (hover, hp) = (self.on_hover.clone(), path.clone());
                        move |entered, window, cx| {
                            if *entered
                                && let Some(f) = &hover
                            {
                                f(&hp, window, cx)
                            }
                        }
                    })
                    .child((w.build)(window, cx))
                    .into_any_element(),
                MenuEntry::Action(a) | MenuEntry::Submenu(a, _) => {
                    let is_sub = matches!(entry, MenuEntry::Submenu(..));
                    // One item is lit, as in Qt: on the way to another item the one
                    // whose submenu is still open is not (inside it, it is current).
                    let on = self.nav.current(level) == Some(i);
                    let id = path_id(&self.id, &path);
                    let mut item = row(id, a, is_sub, marks)
                        .state(if on { State::hover() } else { State::NORMAL })
                        .disabled(a.disabled);
                    let (hover, click) = (self.on_hover.clone(), self.on_activate.clone());
                    let (hp, cp) = (path.clone(), path.clone());
                    item = item.on_hover(move |entered, window, cx| {
                        if entered
                            && let Some(f) = &hover
                        {
                            f(&hp, window, cx)
                        }
                    });
                    if let Some(f) = click {
                        item = item.on_click(move |window, cx| f(&cp, window, cx));
                    }
                    let mut wrap = div().relative().child(item);
                    if open_here == Some(i)
                        && let Some(children) = entry.children()
                    {
                        let sub = self.panel(level + 1, &path, children, None, window, cx);
                        wrap = wrap.child(
                            deferred(Fan { row_width: px(width - 2.0), children: vec![sub] })
                                .with_priority(level + 1),
                        );
                    }
                    wrap.into_any_element()
                }
            };
            list = list.child(el);
        }

        let (title, header) = top.take().unwrap_or((None, None));
        let muted = hsla(crate::style::paint::muted(&style, State::NORMAL));
        popup_panel(&style)
            .id(level_id(&self.id, level))
            .w(px(width))
            .occlude()
            // Its own clicks and wheel are not what lies under it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .when_some(title, |d, t| d.child(div().px(px(8.)).pb(px(2.)).text_color(muted).child(t)))
            .when_some(header, |d, h| d.child(div().mx(px(MENU_HEADER_INSET)).mb(px(3.)).child(h)))
            .child(div().relative().child(list).child(scroll_bar(child_id(&level_id(&self.id, level), "bar"), &scroll)))
            .into_any_element()
    }
}

/// Width of a menu's scrollbar, px: it lies in the space items leave free at
/// their right end ([`super::container::MENU_INSET`] and their tail), over no
/// text, so nothing moves when it appears.
const MENU_BAR: f32 = 8.0;

/// The thin scrollbar at the right edge of a menu's list, `scroll`: there
/// while the list is longer than the menu.
pub(super) fn scroll_bar(id: ElementId, scroll: &ScrollHandle) -> AnyElement {
    let (offset, max, page) = (scroll.offset(), scroll.max_offset().y, scroll.bounds().size.height);
    // The list is measured as it is laid out, after this: once it has another
    // length than the bar was made for, draw again.
    let measured = scroll.clone();
    let check = canvas(
        move |_, window, _| {
            if measured.max_offset().y != max || measured.bounds().size.height != page {
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    );
    let to = scroll.clone();
    let bar = (max > px(0.5)).then(|| {
        div().size_full().occlude().debug_selector(|| "menu-scrollbar".into()).child(
            Scrollbar::new(id, f64::from(-f32::from(offset.y)), f64::from(f32::from(max)), f64::from(f32::from(page)))
                .vertical()
                .width(MENU_BAR)
                .on_scroll(move |v, window, _| {
                    to.set_offset(point(to.offset().x, px(-(v as f32))));
                    window.refresh();
                }),
        )
    });
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .w(px(MENU_BAR))
        .child(check.absolute().size_0())
        .children(bar)
        .into_any_element()
}

/// A header's inset from the panel's sides, px.
const MENU_HEADER_INSET: f32 = 4.0;

/// Whether the menu of `entries` needs a column for its check marks: one of
/// its checkable items has an icon, which takes the mark's usual place.
fn mark_column(entries: &[MenuEntry]) -> bool {
    entries.iter().filter_map(MenuEntry::item).any(|a| a.icon.is_some() && a.check != Check::None)
}

fn row(id: impl Into<ElementId>, a: &MenuAction, submenu: bool, marks: bool) -> MenuItem {
    let mut item = MenuItem::new(id, a.label.clone()).icon_rc(a.icon.clone()).mark_column(marks);
    if let Some(s) = &a.shortcut {
        item = item.shortcut(s.clone());
    }
    item = match a.check {
        Check::None => item,
        Check::Check(on) => item.checked(on),
        Check::Radio(on) => item.radio(on),
    };
    if let Some(s) = &a.selector {
        item = item.selector(s.clone());
    }
    if let Some(t) = &a.tooltip {
        item = item.tooltip(t.clone());
    }
    if submenu {
        item = item.submenu();
    }
    item
}

fn level_id(id: &ElementId, level: usize) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), SharedString::from(format!("level{level}")))
}

fn path_id(id: &ElementId, path: &[usize]) -> ElementId {
    let key = path.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(".");
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), SharedString::from(format!("item{key}")))
}

impl RenderOnce for Menu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let entries = self.entries.clone();
        let mut me = self;
        let top = Some((me.title.clone(), me.header.take()));
        me.panel(0, &[], &entries, top, window, cx)
    }
}

/// Places a submenu beside the row it sits in: right of the parent panel,
/// or left of it when the window has no room on the right; moved up as far
/// as it must to stay inside the window.
struct Fan {
    /// The parent panel's inner width: from the row's left to its right edge.
    row_width: Pixels,
    children: Vec<AnyElement>,
}

impl Element for Fan {
    type RequestLayoutState = Vec<LayoutId>;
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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let ids: Vec<LayoutId> = self.children.iter_mut().map(|c| c.request_layout(window, cx)).collect();
        // Pinned to the row's top-left: with no insets an absolute box sits
        // at its static place, under the row, and the submenu opened a row
        // too low.
        let inset = Edges { top: px(0.).into(), left: px(0.).into(), ..Edges::auto() };
        let style = Style { position: Position::Absolute, display: Display::Flex, inset, ..Style::default() };
        (window.request_layout(style, ids.iter().copied(), cx), ids)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        ids: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(size) = ids.iter().map(|id| window.layout_bounds(*id)).reduce(|a, b| a.union(&b)).map(|b| b.size)
        else {
            return;
        };
        let at = fan_origin(
            (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
            f32::from(self.row_width),
            (f32::from(size.width), f32::from(size.height)),
            (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height)),
        );
        let offset = point(px(at.0 - f32::from(bounds.origin.x)), px(at.1 - f32::from(bounds.origin.y)));
        window.with_element_offset(point(offset.x.round(), offset.y.round()), |window| {
            for child in &mut self.children {
                child.prepaint(window, cx);
            }
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _ids: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for child in &mut self.children {
            child.paint(window, cx);
        }
    }
}

/// Where a submenu of `size` goes for a row at `row` (its top-left)
/// `row_width` wide, in a window of `window` size.
fn fan_origin(row: (f32, f32), row_width: f32, size: (f32, f32), window: (f32, f32)) -> (f32, f32) {
    let right = row.0 + row_width - OVERLAP;
    let left = row.0 - size.0 + OVERLAP;
    let x = if right + size.0 <= window.0 - MARGIN || left < MARGIN {
        right.min(window.0 - MARGIN - size.0).max(MARGIN.min(right))
    } else {
        left
    };
    let y = (row.1 - PANEL_TOP).min(window.1 - MARGIN - size.1).max(MARGIN);
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str) -> MenuEntry {
        MenuEntry::action(MenuAction::new(label.to_string()))
    }

    fn off(label: &str) -> MenuEntry {
        MenuEntry::action(MenuAction::new(label.to_string()).disabled(true))
    }

    /// Undo, —, (Paste), View ▸ [Dots, Lines, Theme ▸ [Dark, Light]], Quit
    fn menu() -> Vec<MenuEntry> {
        vec![
            item("Undo"),
            MenuEntry::Separator,
            off("Paste"),
            MenuEntry::submenu(
                MenuAction::new("View"),
                vec![
                    MenuEntry::section("Grid"),
                    item("Dots"),
                    item("Lines"),
                    MenuEntry::submenu(MenuAction::new("Theme"), vec![item("Dark"), item("Light")]),
                ],
            ),
            item("Quit"),
        ]
    }

    #[test]
    fn the_keyboard_passes_over_a_widget_row() {
        let m = vec![item("A"), MenuEntry::widget(200.0, |_, _| div().into_any_element()), item("B")];
        assert!(!m[1].selectable());
        let mut nav = MenuNav::first(&m);
        nav.step(&m, 1);
        assert_eq!(nav.current(0), Some(2));
        // The pointer resting on it closes nothing it should not, and runs nothing.
        nav.hover(&[1]);
        assert!(nav.settle(&m, &[1]));
        assert!(matches!(nav.activate(&m), Activation::Nothing));
    }

    #[test]
    fn up_and_down_skip_separators_headers_and_greyed_items_and_wrap() {
        let m = menu();
        let mut nav = MenuNav::first(&m);
        assert_eq!(nav.current(0), Some(0));
        nav.step(&m, 1);
        assert_eq!(nav.current(0), Some(3), "past the line and Paste");
        nav.step(&m, 1);
        nav.step(&m, 1);
        assert_eq!(nav.current(0), Some(0), "wraps");
        nav.step(&m, -1);
        assert_eq!(nav.current(0), Some(4));
        let mut fresh = MenuNav::new();
        fresh.step(&m, -1);
        assert_eq!(fresh.current(0), Some(4), "Up with nothing current takes the last");
    }

    #[test]
    fn enter_opens_a_submenu_at_its_first_item_and_left_closes_it() {
        let m = menu();
        let mut nav = MenuNav::first(&m);
        nav.step(&m, 1);
        assert_eq!(nav.activate(&m), Activation::Opened);
        assert_eq!(nav.depth(), 2);
        assert_eq!(nav.current(1), Some(1), "past the section header");
        nav.step(&m, 1);
        nav.step(&m, 1);
        assert!(nav.enter(&m), "Right into Theme");
        assert_eq!(nav.current_path(), Some(vec![3, 3, 0]));
        assert_eq!(nav.activate(&m), Activation::Run(vec![3, 3, 0]));
        assert!(nav.back() && nav.back());
        assert_eq!(nav.depth(), 1);
        assert!(!nav.back(), "the menu itself stays");
        assert_eq!(nav.current(0), Some(3), "its item still current");
    }

    #[test]
    fn hovering_moves_the_current_item_and_settling_opens_or_closes() {
        let m = menu();
        let mut nav = MenuNav::new();
        nav.hover(&[3]);
        assert_eq!((nav.current(0), nav.depth()), (Some(3), 1), "not open yet");
        assert!(nav.settle(&m, &[3]));
        assert_eq!(nav.depth(), 2);
        assert_eq!(nav.current(1), None, "opened by the pointer: nothing current inside");
        // Into the submenu, then back over its own item: it stays open.
        nav.hover(&[3, 2]);
        nav.hover(&[3]);
        assert!(nav.settle(&m, &[3]));
        assert_eq!(nav.depth(), 2);
        // Onto Quit, but away again before it settles: nothing changes.
        nav.hover(&[4]);
        nav.hover(&[3]);
        assert!(!nav.settle(&m, &[4]));
        assert_eq!(nav.depth(), 2);
        nav.hover(&[4]);
        assert!(nav.settle(&m, &[4]));
        assert_eq!(nav.depth(), 1, "Quit closes the submenu");
        nav.hover(&[3, 1]);
        assert_eq!(nav.current(0), Some(4), "a closed panel's item cannot be hovered");
    }

    #[test]
    fn crossing_another_item_on_the_way_into_a_submenu_does_not_close_it() {
        let m = menu();
        let mut nav = MenuNav::new();
        nav.open(&m, &[3]);
        // From View over Quit into View's submenu, before Quit settled.
        assert!(nav.hover(&[4]));
        assert!(nav.hover(&[3, 2]));
        assert_eq!(nav.current(0), Some(3), "View again, where the pointer is");
        assert!(!nav.settle(&m, &[4]), "Quit's rest is over");
        assert_eq!(nav.depth(), 2);
        assert!(!nav.hover(&[3, 2]), "nothing new");
    }

    #[test]
    fn a_submenu_opens_after_a_rest_and_another_takes_its_place_as_soon() {
        let m = menu();
        let (mut nav, mut hover) = (MenuNav::new(), MenuHover::default());
        let wait = hover.enter(&mut nav, &[3]).expect("a new item");
        assert_eq!((wait.after(), nav.current(0), nav.depth()), (SUBMENU_OPEN_DELAY, Some(3), 1));
        assert_eq!(hover.settle(&mut nav, &m, wait, px(50.)), None);
        assert_eq!(nav.opened(), &[3]);
        assert_eq!(hover.enter(&mut nav, &[3]), None, "nothing new");

        // Straight onto another item: lit at once, and as long until View's closes.
        let first = hover.enter(&mut nav, &[4]).unwrap();
        assert_eq!((nav.current(0), nav.opened()), (Some(4), &[3][..]));
        let early = first.after();
        let second = hover.settle(&mut nav, &m, first, px(50.)).expect("one look is no pause");
        assert_eq!(early + second.after(), SUBMENU_OPEN_DELAY);
        assert_eq!(hover.settle(&mut nav, &m, second, px(51.)), None);
        assert_eq!(nav.depth(), 1);
    }

    #[test]
    fn a_submenu_stays_while_the_pointer_travels_and_a_wait_from_before_does_nothing() {
        let m = menu();
        let (mut nav, mut hover) = (MenuNav::new(), MenuHover::default());
        nav.open(&m, &[3]);
        // Sideways over Quit, either way (a submenu may open to the left).
        let mut wait = hover.enter(&mut nav, &[4]).unwrap();
        for x in [100., 110., 120., 115.] {
            wait = hover.settle(&mut nav, &m, wait, px(x)).expect("still moving");
            assert_eq!(nav.opened(), &[3]);
        }
        // It arrives: Quit's wait is over.
        assert!(hover.enter(&mut nav, &[3, 2]).is_some());
        assert_eq!(hover.settle(&mut nav, &m, wait, px(115.)), None);
        assert_eq!((nav.opened(), nav.current(1)), (&[3][..], Some(2)));

        // Nor does one from before the menu was opened anew.
        let wait = hover.enter(&mut nav, &[3, 3]).unwrap();
        hover.cancel();
        assert_eq!(hover.settle(&mut nav, &m, wait, px(0.)), None);
        assert_eq!(nav.opened(), &[3]);
    }

    #[test]
    fn check_marks_get_a_column_only_where_a_checkable_item_has_an_icon() {
        let icon = || -> Icon { Rc::new(|_| div().into_any_element()) };
        let plain = MenuEntry::action(MenuAction::new("Open").icon(icon()));
        let checked = MenuEntry::action(MenuAction::new("Snap").checked(true));
        let both = MenuEntry::action(MenuAction::new("Dark").checked(false).icon(icon()));
        assert!(!mark_column(&[plain.clone(), checked.clone()]));
        assert!(mark_column(&[plain, checked, both]));
    }

    #[test]
    fn a_click_opens_a_submenu_at_once_and_a_greyed_item_does_nothing() {
        let m = menu();
        let mut nav = MenuNav::new();
        assert!(nav.open(&m, &[3]));
        assert!(nav.open(&m, &[3, 3]));
        assert_eq!(nav.opened(), &[3, 3]);
        assert_eq!(nav.depth(), 3);
        assert!(nav.open(&m, &[0]), "a plain item closes them");
        assert_eq!(nav.depth(), 1);
        nav.hover(&[2]);
        assert_eq!(nav.activate(&m), Activation::Nothing);
        assert!(entry_at(&m, &[3, 3, 1]).is_some_and(|e| e.item().unwrap().label == "Light"));
    }

    #[test]
    fn a_submenu_opens_right_of_its_panel_or_left_where_there_is_no_room() {
        // A 200 px wide panel at x 100; a 150 x 100 submenu.
        assert_eq!(fan_origin((100.0, 50.0), 200.0, (150.0, 100.0), (800.0, 600.0)), (299.0, 46.0));
        // At the right edge: to the left of the panel.
        assert_eq!(fan_origin((600.0, 50.0), 200.0, (150.0, 100.0), (800.0, 600.0)), (451.0, 46.0));
        // No room either side: kept inside the window.
        assert_eq!(fan_origin((10.0, 50.0), 200.0, (700.0, 100.0), (800.0, 600.0)), (96.0, 46.0));
        // Near the bottom: moved up.
        assert_eq!(fan_origin((100.0, 560.0), 200.0, (150.0, 100.0), (800.0, 600.0)), (299.0, 496.0));
    }
}

/// Tooltips, in a window: GPUI shows them, the menu places them.
#[cfg(test)]
mod tooltip_tests {
    use std::time::Duration;

    use gpui_kit::gpui::{point, Context, Modifiers, Pixels, Point, Render};
    use gpui_kit::{TestAppContext, VisualTestContext};

    use super::*;

    const LONG: &str = "A much longer description, the kind a node type gives, which has to wrap \
                        onto several lines rather than run across the whole window.";

    /// A menu a host drives: hover settles at once, a click is logged.
    struct Host {
        nav: MenuNav,
        open: bool,
        ran: Vec<Vec<usize>>,
    }

    fn entries() -> Vec<MenuEntry> {
        let item = |label: &'static str| MenuAction::new(label).selector(label);
        vec![
            MenuEntry::action(item("told").tooltip("Says what it does")),
            MenuEntry::action(item("plain")),
            MenuEntry::action(item("off").tooltip("Greyed, still told").disabled(true)),
            MenuEntry::action(item("long").tooltip(LONG)),
            MenuEntry::submenu(
                item("more").tooltip("Opens more"),
                vec![MenuEntry::action(item("inner").tooltip("Told in a submenu"))],
            ),
            MenuEntry::action(item("empty").tooltip("")),
        ]
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (hover, run) = (cx.entity(), cx.entity());
            div().size_full().p(px(10.)).flex().items_start().when(self.open, |d| {
                d.child(
                    Menu::new("menu", entries(), self.nav.clone())
                        .on_hover(move |path, _, cx| {
                            hover.update(cx, |h, cx| {
                                h.nav.hover(path);
                                h.nav.settle(&entries(), path);
                                cx.notify();
                            })
                        })
                        .on_activate(move |path, _, cx| run.update(cx, |h, _| h.ran.push(path.to_vec()))),
                )
            })
        }
    }

    fn open(cx: &mut TestAppContext) -> (gpui_kit::gpui::Entity<Host>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            assert!(crate::style::install_preset("dracula", cx));
        });
        let (host, cx) = cx.add_window_view(|_, _| Host { nav: MenuNav::new(), open: true, ran: Vec::new() });
        draw(cx);
        (host, cx)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }

    fn bounds(cx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
        cx.debug_bounds(Box::leak(selector.to_string().into_boxed_str()))
    }

    fn tip(cx: &mut VisualTestContext, text: &str) -> Option<Bounds<Pixels>> {
        bounds(cx, &format!("menu-tip:{text}"))
    }

    /// Move onto `at` and stay long enough for a tooltip.
    fn rest(cx: &mut VisualTestContext, at: Point<Pixels>) {
        cx.simulate_mouse_move(at, None, Modifiers::default());
        draw(cx);
        cx.executor().advance_clock(Duration::from_millis(700));
        cx.run_until_parked();
        draw(cx);
    }

    /// The widest item has room for its texts once they snap to pixels.
    #[gpui_kit::test]
    fn an_item_asks_for_whole_pixels_and_one_to_spare(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);
        cx.update(|window, cx| {
            let style = cx.lace().clone();
            for (label, key) in [("Invert Selection", "Ctrl+Shift+I"), ("Copy", "Ctrl+C")] {
                let mut text = |t: &str| crate::controls::button::measure_text(t, window, &style);
                let texts = text(label) + text(key);
                let bare = MenuItem::new("bare", "").shortcut(" ").needed_width(window, &style);
                let gap = bare - crate::controls::button::measure_text(" ", window, &style).ceil() - 2.0;
                let item = MenuItem::new("item", label).shortcut(key).needed_width(window, &style);
                assert!(item - gap >= texts + 2.0, "{label}: {item} for {texts} and {gap}");
            }
        });
    }

    /// A short label beside a long shortcut.
    struct Keys;

    impl Render for Keys {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let entries = vec![
                MenuEntry::action(MenuAction::new("New").shortcut("Ctrl+N")),
                MenuEntry::action(MenuAction::new("Go").shortcut("Ctrl+Shift+Alt+S").selector("keys")),
            ];
            div().size_full().flex().items_start().child(Menu::new("keys-menu", entries, MenuNav::new()))
        }
    }

    /// A shortcut longer than its label is not cut while the row has room.
    #[gpui_kit::test]
    fn a_long_shortcut_beside_a_short_label_keeps_its_room(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);
        let (_, cx) = cx.add_window_view(|_, _| Keys);
        draw(cx);
        let hint = cx.debug_bounds("keys-hint").expect("the shortcut is drawn");
        let text = cx.update(|window, cx| {
            let style = cx.lace().clone();
            crate::controls::button::measure_text("Ctrl+Shift+Alt+S", window, &style)
        });
        assert!(f32::from(hint.size.width) >= text + 16.0, "{hint:?} for {text} and the gap");
    }

    /// Twenty items in a menu `height` px high.
    struct Long {
        height: f32,
    }

    impl Render for Long {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let entries: Vec<_> = (0..20)
                .map(|i| MenuEntry::action(MenuAction::new(format!("Item {i}")).selector(format!("item-{i}"))))
                .collect();
            div().size_full().flex().items_start().child(Menu::new("long", entries, MenuNav::new()).max_height(self.height))
        }
    }

    /// A menu with more items than it shows has a scrollbar, clear of their
    /// texts, that a drag scrolls it with; one that fits has none.
    #[gpui_kit::test]
    fn a_long_menu_has_a_thin_scrollbar(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            assert!(crate::style::install_preset("dracula", cx));
        });
        let (host, cx) = cx.add_window_view(|_, _| Long { height: 120.0 });
        draw(cx);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        draw(cx);
        let bar = bounds(cx, "menu-scrollbar").expect("a bar");
        let first = bounds(cx, "item-0").unwrap();
        assert_eq!((bar.size.width, bar.size.height), (px(MENU_BAR), px(120.)));
        assert!(bar.left() >= first.right() - px(8.), "in the items' free end: {bar:?} {first:?}");

        let grab = point(bar.center().x, bar.top() + px(6.));
        cx.simulate_mouse_move(grab, None, Modifiers::default());
        cx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(point(grab.x, bar.bottom()), Some(MouseButton::Left), Modifiers::default());
        cx.simulate_mouse_up(point(grab.x, bar.bottom()), MouseButton::Left, Modifiers::default());
        draw(cx);
        assert!(bounds(cx, "item-19").unwrap().bottom() <= bar.bottom() + px(1.), "dragged to the end");

        host.update(cx, |h, cx| {
            h.height = 2000.0;
            cx.notify();
        });
        draw(cx);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        draw(cx);
        assert!(bounds(cx, "menu-scrollbar").is_none(), "it all fits");
    }

    fn rest_on(cx: &mut VisualTestContext, row: &str) -> Bounds<Pixels> {
        let at = bounds(cx, row).unwrap_or_else(|| panic!("row {row}"));
        rest(cx, at.center());
        at
    }

    fn inside(cx: &mut VisualTestContext, b: Bounds<Pixels>) -> bool {
        let size = cx.update(|window, _| window.viewport_size());
        b.left() >= px(0.) && b.top() >= px(0.) && b.right() <= size.width && b.bottom() <= size.height
    }

    #[gpui_kit::test]
    fn a_tooltip_waits_sits_beside_its_item_and_leaves_with_it(cx: &mut TestAppContext) {
        let (host, cx) = open(cx);
        let row = bounds(cx, "told").unwrap();
        cx.simulate_mouse_move(row.center(), None, Modifiers::default());
        draw(cx);
        assert!(tip(cx, "Says what it does").is_none(), "not at once");

        rest(cx, row.center());
        let shown = tip(cx, "Says what it does").expect("after the delay");
        assert!(shown.left() >= row.right(), "beside the menu: {shown:?} {row:?}");
        assert_eq!(shown.top(), row.top().round(), "level with its item");
        assert!(inside(cx, shown));

        // The item still takes its click, and keeps the current item.
        cx.simulate_click(row.center(), Modifiers::default());
        draw(cx);
        host.read_with(cx, |h, _| {
            assert_eq!(h.ran, vec![vec![0]]);
            assert_eq!(h.nav.current(0), Some(0));
        });

        rest_on(cx, "plain");
        assert!(tip(cx, "Says what it does").is_none(), "gone with its item");
        rest_on(cx, "empty");
        assert!(tip(cx, "").is_none(), "empty text is none");
    }

    #[gpui_kit::test]
    fn greyed_long_submenu_and_inner_items_show_theirs(cx: &mut TestAppContext) {
        let (_host, cx) = open(cx);
        rest_on(cx, "off");
        assert!(tip(cx, "Greyed, still told").is_some());

        let row = rest_on(cx, "long");
        let shown = tip(cx, LONG).expect("the long one");
        assert!(shown.size.width <= px(320.), "{shown:?}");
        assert!(shown.size.height > row.size.height, "wrapped: {shown:?}");
        assert!(inside(cx, shown) && shown.left() >= row.right());

        let row = rest_on(cx, "more");
        let shown = tip(cx, "Opens more").expect("a submenu's item");
        let inner = bounds(cx, "inner").expect("its submenu is open");
        assert!(shown.top() >= row.bottom(), "below its item: {shown:?} {row:?}");
        assert!(shown.right() <= inner.left() || shown.top() >= inner.bottom(), "clear of the submenu");

        let row = rest_on(cx, "inner");
        let shown = tip(cx, "Told in a submenu").expect("inside a submenu");
        assert!(shown.left() >= row.right() && inside(cx, shown));
    }

    #[gpui_kit::test]
    fn the_keyboard_shows_none_and_closing_the_menu_takes_it_away(cx: &mut TestAppContext) {
        let (host, cx) = open(cx);
        host.update(cx, |h, cx| {
            h.nav = MenuNav::first(&entries());
            cx.notify();
        });
        draw(cx);
        cx.executor().advance_clock(Duration::from_millis(700));
        draw(cx);
        assert!(tip(cx, "Says what it does").is_none(), "current, but not pointed at");

        rest_on(cx, "told");
        assert!(tip(cx, "Says what it does").is_some());
        cx.simulate_keystrokes("down");
        draw(cx);
        assert!(tip(cx, "Says what it does").is_none(), "a key press hides it");

        cx.simulate_mouse_move(point(px(500.), px(500.)), None, Modifiers::default());
        rest_on(cx, "told");
        host.update(cx, |h, cx| {
            h.open = false;
            cx.notify();
        });
        draw(cx);
        assert!(tip(cx, "Says what it does").is_none(), "gone with the menu");
    }
}

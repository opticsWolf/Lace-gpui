//! `ItemView`: the tree / table / list view over an [`ItemModel`].
//!
//! ```ignore
//! let model = cx.new(|_| ItemModel::table(["Name", "Qty", "Kind"], rows));
//! let view = cx.new(|cx| {
//!     ItemView::new(&model, Mode::Table, cx)
//!         .column(0, Column::stretch())
//!         .column(1, Column::fixed(80.).delegate(Delegate::number(0., 100., 1., 0)))
//!         .column(2, Column::contents().delegate(Delegate::choice(["low", "high"])))
//! });
//! ```
//!
//! Rows are virtualised (`uniform_list`), so a view holds hundreds of
//! thousands of rows; only visible rows are built each frame.

use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::AppContext;
use gpui_kit::gpui::{
    canvas, div, point, AccessibleAction, ClickEvent, prelude::FluentBuilder, px, uniform_list, AnyElement, App, Context,
    DispatchPhase, Div, ElementId, Entity, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, Role,
    ScrollStrategy, ScrollEvent, SharedString, StatefulInteractiveElement, Styled, Subscription,
    TextRun, UniformListScrollHandle, Window,
};

use super::model::{ItemModel, ModelEvent, NodeId, Value};
use crate::controls::{
    check_indicator, header_section, item_row_div, radio_indicator, ComboBox, DynamicRange, DynamicSlider,
    Interaction, LineEdit, Margin, ProgressBar, PushButton, Scrollbar, ScrollbarVisibility, Slider, Sort, SpinBox, Switch,
    SCROLLING_LINGER_MS,
};
use crate::glyph::{self, Dir};
use crate::style::rules;
use crate::style::{hsla, ActiveStyle, LaceStyle, State};

/// Indent per tree level, px.
pub const INDENT: f32 = 20.0;
/// Width of the expand / collapse chevron, px.
pub const BRANCH: f32 = 16.0;
/// Cell padding, px.
pub const CELL_PAD: f32 = 4.0;
/// Width of a resize grip at a header section's right edge, px.
const GRIP: f32 = 6.0;
/// Smallest column a drag leaves, px.
const MIN_COLUMN: f32 = 24.0;
const COLUMN_OVERSCAN: f32 = 64.0;

/// Indices of columns overlapping a half-open pixel interval.
fn intersecting_columns(edges: &[f32], left: f32, right: f32) -> Range<usize> {
    let first = edges[1..].partition_point(|&end| end <= left);
    if right <= left {
        return first..first;
    }
    let end = edges[..edges.len() - 1].partition_point(|&start| start < right);
    first..end.max(first)
}

/// How the view lays out rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Indented rows with expand chevrons (`QTreeView`).
    #[default]
    Tree,
    /// Flat rows with grid lines (`QTableView`).
    Table,
    /// Flat rows, one column, no header (`QListView`).
    List,
}

/// How a column takes its width (`QHeaderView::ResizeMode`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resize {
    /// Fixed width.
    Fixed(f32),
    /// Starts at the width; the user drags the header edge.
    Interactive(f32),
    /// Shares the space the other columns leave.
    Stretch,
    /// Fits the header and cells.
    Contents,
}

/// Selection behaviour (`QAbstractItemView::SelectionMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionMode {
    /// No selection.
    None,
    /// One row.
    #[default]
    Single,
    /// Ctrl toggles, Shift extends.
    Extended,
}

/// Horizontal alignment of a column's cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// Numbers right, everything else left.
    #[default]
    Auto,
    /// Left.
    Left,
    /// Centre.
    Center,
    /// Right.
    Right,
}

/// Which edge of the viewport anchors a pinned column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin {
    /// Before the scrolling columns.
    Left,
    /// After the scrolling columns.
    Right,
}

struct ColumnLayout {
    center: Range<usize>,
    left_width: f32,
    center_width: f32,
    right_width: f32,
    scroll_max: f32,
}

impl ColumnLayout {
    fn new(edges: &[f32], viewport: f32, pin: impl Fn(usize) -> Option<Pin>) -> Self {
        let count = edges.len() - 1;
        let left = (0..count).take_while(|&c| pin(c) == Some(Pin::Left)).count();
        let right = (left..count).rev().take_while(|&c| pin(c) == Some(Pin::Right)).count();
        let center = left..count - right;
        let left_width = edges[left].min(viewport);
        let right_width = (edges[count] - edges[center.end]).min(viewport - left_width);
        let center_width = viewport - left_width - right_width;
        let scroll_max = if center_width > 0.0 {
            (edges[center.end] - edges[left] - center_width).max(0.0)
        } else {
            0.0
        };
        Self { center, left_width, center_width, right_width, scroll_max }
    }

    fn rendered(&self, edges: &[f32], scroll: f32) -> Range<usize> {
        if self.center_width <= 0.0 {
            return self.center.start..self.center.start;
        }
        let x = edges[self.center.start] + scroll;
        let range = intersecting_columns(edges, x - COLUMN_OVERSCAN, x + self.center_width + COLUMN_OVERSCAN);
        range.start.max(self.center.start)..range.end.min(self.center.end)
    }

    fn visible(&self, edges: &[f32], scroll: f32) -> Range<usize> {
        let x = edges[self.center.start] + scroll;
        let range = intersecting_columns(edges, x, x + self.center_width);
        range.start.min(self.center.end)..range.end.min(self.center.end)
    }

    fn groups(
        &self,
        count: usize,
        (center, offset): (Range<usize>, f32),
        separator: Hsla,
        editor: Option<(f32, AnyElement)>,
        mut cell: impl FnMut(usize) -> AnyElement,
    ) -> [Div; 3] {
        let content = |width| div().flex().flex_none().relative().w(px(width)).h_full().overflow_hidden();
        let left = content(self.left_width)
            .children((0..self.center.start).map(&mut cell))
            .when(self.center.start > 0, |d| d.child(Self::separator(separator).right_0()));
        let middle = content(self.center_width)
            .child(div().relative().left(px(offset)).flex().flex_none().h_full().children(center.map(&mut cell)))
            .when_some(editor, |d, (x, cell)| d.child(div().absolute().left(px(x)).top_0().h_full().child(cell)));
        let right = content(self.right_width).justify_end()
            .children((self.center.end..count).map(cell))
            .when(self.center.end < count, |d| d.child(Self::separator(separator).left_0()));
        [left, middle, right]
    }

    fn separator(color: Hsla) -> Div {
        div().absolute().top_0().bottom_0().w(px(1.)).bg(color)
    }
}

/// What a custom delegate gets to paint a cell.
pub struct CellCtx<'a> {
    /// Row.
    pub node: NodeId,
    /// Column.
    pub column: usize,
    /// The cell.
    pub value: &'a Value,
    /// The row is selected.
    pub selected: bool,
    /// The row is enabled.
    pub enabled: bool,
    /// The style.
    pub style: &'a LaceStyle,
}

type CustomCell = Rc<dyn Fn(&CellCtx, &mut Window, &mut App) -> AnyElement>;
type RowAction = Rc<dyn Fn(NodeId, &mut Window, &mut App)>;
type RowLabel = Rc<dyn Fn(NodeId, &App) -> Option<SharedString>>;
type CellLabel = Rc<dyn Fn(NodeId, usize, &Value, &App) -> Option<SharedString>>;

/// How a column shows and edits its cells (`QStyledItemDelegate`).
#[derive(Clone, Default)]
pub enum Delegate {
    /// Text; edited in a line edit.
    #[default]
    Text,
    /// Text, never edited.
    ReadOnly,
    /// A number; edited with a spin box.
    Number {
        /// Minimum.
        min: f64,
        /// Maximum.
        max: f64,
        /// Step.
        step: f64,
        /// Decimals shown.
        decimals: usize,
    },
    /// One of `choices`; edited with a combo box.
    Choice(Rc<[SharedString]>),
    /// A flag shown as a check box, toggled in place.
    Check,
    /// A flag shown as a switch, toggled in place.
    Switch,
    /// A flag shown as a checkable push button labelled `label`, toggled in
    /// place.
    Toggle(SharedString),
    /// One flag per sibling group shown as radio buttons: choosing a row
    /// sets it and clears the column in the rows that share its parent.
    Radio,
    /// A number dragged on a slider in place, its value beside it.
    Slider {
        /// Minimum.
        min: f64,
        /// Maximum.
        max: f64,
        /// Step.
        step: f64,
        /// Decimals shown.
        decimals: usize,
    },
    /// A number dragged on a [`DynamicSlider`] in place: its limits follow
    /// the value (±50 % by default).
    DynamicSlider(DynamicRange),
    /// A progress bar over `0..=max`.
    Progress(f64),
    /// A button in every row, labelled `label`.
    Button(SharedString, RowAction),
    /// Anything: the closure builds the cell.
    Custom(CustomCell),
}

impl Delegate {
    /// A number editor.
    pub fn number(min: f64, max: f64, step: f64, decimals: usize) -> Self {
        Delegate::Number { min, max, step, decimals }
    }

    /// A choice editor.
    pub fn choice(choices: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        Delegate::Choice(choices.into_iter().map(Into::into).collect())
    }

    /// A toggle button labelled `label`.
    pub fn toggle(label: impl Into<SharedString>) -> Self {
        Delegate::Toggle(label.into())
    }

    /// A slider over `min..=max`.
    pub fn slider(min: f64, max: f64, step: f64, decimals: usize) -> Self {
        Delegate::Slider { min, max, step, decimals }
    }

    /// A slider whose limits follow the value.
    pub fn dynamic_slider(range: DynamicRange) -> Self {
        Delegate::DynamicSlider(range)
    }

    /// A button.
    pub fn button(label: impl Into<SharedString>, f: impl Fn(NodeId, &mut Window, &mut App) + 'static) -> Self {
        Delegate::Button(label.into(), Rc::new(f))
    }

    /// A custom cell.
    pub fn custom(f: impl Fn(&CellCtx, &mut Window, &mut App) -> AnyElement + 'static) -> Self {
        Delegate::Custom(Rc::new(f))
    }

    fn editable(&self) -> bool {
        matches!(self, Delegate::Text | Delegate::Number { .. } | Delegate::Choice(_))
    }

    fn display_text(&self, value: &Value) -> SharedString {
        match self {
            Delegate::Number { decimals, .. } | Delegate::Slider { decimals, .. } => value.display(Some(*decimals)),
            Delegate::DynamicSlider(range) => value.display(Some(range.decimals)),
            Delegate::Button(label, _) | Delegate::Toggle(label) => label.clone(),
            Delegate::Progress(max) => progress_label(value.as_f64().unwrap_or(0.0), *max),
            _ => value.display(None),
        }
    }
}

/// A column's layout and delegate.
#[derive(Clone)]
pub struct Column {
    /// Width rule.
    pub resize: Resize,
    /// Delegate.
    pub delegate: Delegate,
    /// Alignment.
    pub align: Align,
    /// Margin of the editor or button delegate inside the cell; `None`
    /// takes the view's (see [`ItemView::delegate_margins`]).
    pub margin: Option<Margin>,
    /// Pinned edge. See the pin builder for the required ordering.
    pub pin: Option<Pin>,
}

impl Default for Column {
    fn default() -> Self {
        Self { resize: Resize::Interactive(120.0), delegate: Delegate::Text, align: Align::Auto, margin: None, pin: None }
    }
}

impl Column {
    /// A user-resizable column, `w` px to start.
    pub fn interactive(w: f32) -> Self {
        Self { resize: Resize::Interactive(w), ..Default::default() }
    }
    /// A fixed column.
    pub fn fixed(w: f32) -> Self {
        Self { resize: Resize::Fixed(w), ..Default::default() }
    }
    /// A stretching column.
    pub fn stretch() -> Self {
        Self { resize: Resize::Stretch, ..Default::default() }
    }
    /// A column fitted to its contents.
    pub fn contents() -> Self {
        Self { resize: Resize::Contents, ..Default::default() }
    }
    /// With `delegate`.
    pub fn delegate(mut self, delegate: Delegate) -> Self {
        self.delegate = delegate;
        self
    }
    /// With `align`.
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
    /// The editor / button delegate keeps `margin` from the cell edges:
    /// one number for all sides, `(h, v)`, or `[left, top, right, bottom]`.
    pub fn margin(mut self, margin: impl Into<Margin>) -> Self {
        self.margin = Some(margin.into());
        self
    }

    /// Pin this column. Left pins must form a prefix and right pins a suffix
    /// of the model's column order. Pins outside these runs scroll normally.
    pub fn pin(mut self, side: Pin) -> Self {
        self.pin = Some(side);
        self
    }
}

/// What a view tells its owner.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewEvent {
    /// The selection changed.
    SelectionChanged,
    /// The current row changed.
    CurrentChanged(Option<NodeId>),
    /// A row was activated (double-click, or Enter on a row with nothing to edit).
    Activated(NodeId),
    /// The viewport intersects a different range of rows or unpinned columns.
    VisibleRangeChanged {
        /// Half-open display indices in the current row order.
        rows: Range<usize>,
        /// Half-open model column indices, excluding pinned columns and overscan.
        columns: Range<usize>,
    },
    /// An expanded tree branch needs its children. Add the rows to the
    /// model and call ItemModel::finish_children, even for an empty result.
    ExpandRequested(NodeId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct VisibleRange {
    rows: Range<usize>,
    columns: Range<usize>,
}

/// The sort keys after a click on column `c`'s header, and that column's
/// new direction. A plain click sorts by `c` alone, flipping it when it
/// already leads ascending; a shift-click adds `c` as the lowest-priority key,
/// or flips it in place when it is already a key.
fn next_sort(keys: &mut Vec<(usize, bool)>, c: usize, add: bool) -> (usize, bool) {
    if add {
        if let Some(key) = keys.iter_mut().find(|(sc, _)| *sc == c) {
            key.1 = !key.1;
            return *key;
        }
        keys.push((c, true));
        return (c, true);
    }
    let asc = !matches!(keys.first(), Some(&(sc, true)) if sc == c);
    *keys = vec![(c, asc)];
    (c, asc)
}

fn visible_range_change(last: &mut Option<VisibleRange>, next: VisibleRange) -> Option<ViewEvent> {
    if last.as_ref() == Some(&next) {
        return None;
    }
    let event = ViewEvent::VisibleRangeChanged { rows: next.rows.clone(), columns: next.columns.clone() };
    *last = Some(next);
    Some(event)
}

fn change_expansion(model: &mut ItemModel, id: NodeId, open: Option<bool>) -> Option<ViewEvent> {
    let node = model.node(id)?;
    if !model.has_children(id) {
        return None;
    }
    let to = open.unwrap_or(!node.expanded);
    if to != node.expanded {
        model.set_expanded(id, to);
    }
    (to && model.request_children(id)).then_some(ViewEvent::ExpandRequested(id))
}

#[derive(Clone)]
struct RowData {
    id: NodeId,
    ix: usize,
    depth: usize,
    check: Option<crate::controls::CheckState>,
    has_children: bool,
    expanded: bool,
    loading: bool,
    enabled: bool,
    editable: bool,
}

/// The rows a view shows: listed with their depth, or -- a lazy table --
/// just how many (row `i` is node `i`, depth 0), so a table of millions of
/// rows costs nothing to list.
#[derive(Clone, Debug)]
enum RowList {
    Listed(Vec<(NodeId, usize)>),
    Flat(usize),
}

impl RowList {
    fn len(&self) -> usize {
        match self {
            RowList::Listed(rows) => rows.len(),
            RowList::Flat(n) => *n,
        }
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn get(&self, ix: usize) -> Option<(NodeId, usize)> {
        match self {
            RowList::Listed(rows) => rows.get(ix).copied(),
            RowList::Flat(n) => (ix < *n).then_some((ix, 0)),
        }
    }

    fn position(&self, id: NodeId) -> Option<usize> {
        match self {
            RowList::Listed(rows) => rows.iter().position(|r| r.0 == id),
            RowList::Flat(n) => (id < *n).then_some(id),
        }
    }

    fn ids(&self, range: std::ops::RangeInclusive<usize>) -> Vec<NodeId> {
        range.filter_map(|i| self.get(i)).map(|r| r.0).collect()
    }
}

/// The view.
pub struct ItemView {
    model: Entity<ItemModel>,
    mode: Mode,
    columns: Vec<Column>,
    user_widths: Vec<Option<f32>>,
    widths: Vec<f32>,
    column_edges: Vec<f32>,
    content_widths: (u64, Vec<f32>),
    rows: RowList,
    rows_rev: Option<u64>,
    selection: BTreeSet<NodeId>,
    current: Option<NodeId>,
    anchor: Option<usize>,
    selection_mode: SelectionMode,
    /// Sort keys in priority order, `(column, ascending)`.
    sort: Vec<(usize, bool)>,
    sorting: bool,
    scroll: UniformListScrollHandle,
    hscroll: f32,
    viewport: (f32, f32),
    visible_range: Option<VisibleRange>,
    row_label: Option<RowLabel>,
    cell_label: Option<CellLabel>,
    editing: Option<(NodeId, usize)>,
    editor: Option<Entity<InputState>>,
    editor_sub: Option<Subscription>,
    resizing: Option<(usize, f32, f32, bool)>,
    hovered: Option<NodeId>,
    focus: FocusHandle,
    row_height: f32,
    /// The style's `font_scale` at the last render: row heights, column
    /// widths and paddings grow and shrink with the text.
    scale: f32,
    alternating: bool,
    header: bool,
    grid: bool,
    root_decorated: bool,
    radius: Option<f32>,
    /// The vertical bar's lane sits beside the header: square its top-right.
    header_beside_lane: bool,
    bar_width: Option<f32>,
    overlay: Option<bool>,
    bar_visibility: ScrollbarVisibility,
    bar_last: (f32, f32),
    bar_moved: Option<std::time::Instant>,
    bar_fade: crate::controls::scroll_area::BarFade,
    editor_margin: Margin,
    button_margin: Margin,
    id: ElementId,
    _observe: Subscription,
}

impl EventEmitter<ViewEvent> for ItemView {}

impl Focusable for ItemView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ItemView {
    /// A view over `model`.
    pub fn new(model: &Entity<ItemModel>, mode: Mode, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(model, |_, _, cx| cx.notify());
        let id: ElementId = SharedString::from(format!("item-view-{}", cx.entity_id())).into();
        Self {
            model: model.clone(),
            mode,
            columns: Vec::new(),
            user_widths: Vec::new(),
            widths: Vec::new(),
            column_edges: vec![0.0],
            content_widths: (u64::MAX, Vec::new()),
            rows: RowList::Listed(Vec::new()),
            rows_rev: None,
            selection: BTreeSet::new(),
            current: None,
            anchor: None,
            selection_mode: SelectionMode::Single,
            sort: Vec::new(),
            sorting: false,
            scroll: UniformListScrollHandle::new(),
            hscroll: 0.0,
            viewport: (0.0, 0.0),
            visible_range: None,
            row_label: None,
            cell_label: None,
            editing: None,
            editor: None,
            editor_sub: None,
            resizing: None,
            hovered: None,
            focus: cx.focus_handle(),
            row_height: if mode == Mode::Table { 26.0 } else { 22.0 },
            scale: 1.0,
            alternating: mode == Mode::Table,
            header: mode != Mode::List,
            grid: mode == Mode::Table,
            root_decorated: true,
            radius: None,
            header_beside_lane: false,
            bar_width: None,
            overlay: None,
            bar_visibility: ScrollbarVisibility::Always,
            bar_last: (0.0, 0.0),
            bar_moved: None,
            bar_fade: Default::default(),
            editor_margin: Margin::all(1.0),
            button_margin: Margin::new(4.0, 2.0, 4.0, 2.0),
            id,
            _observe: observe,
        }
    }

    /// Configure column `ix`.
    pub fn column(mut self, ix: usize, column: Column) -> Self {
        if self.columns.len() <= ix {
            self.columns.resize(ix + 1, Column::default());
        }
        self.columns[ix] = column;
        self
    }

    /// Customize accessible row names. Returning None uses the first cell's
    /// accessible label.
    pub fn row_accessibility_label(
        mut self,
        label: impl Fn(NodeId, &App) -> Option<SharedString> + 'static,
    ) -> Self {
        self.row_label = Some(Rc::new(label));
        self
    }

    /// Customize accessible cell names, for example for a custom delegate.
    /// Returning None uses the delegate's display text.
    pub fn cell_accessibility_label(
        mut self,
        label: impl Fn(NodeId, usize, &Value, &App) -> Option<SharedString> + 'static,
    ) -> Self {
        self.cell_label = Some(Rc::new(label));
        self
    }

    fn accessible_cell_label(&self, id: NodeId, column: usize, value: &Value, delegate: &Delegate, cx: &App) -> SharedString {
        self.cell_label.as_ref().and_then(|label| label(id, column, value, cx))
            .unwrap_or_else(|| delegate.display_text(value))
    }

    /// Selection behaviour.
    pub fn selection_mode(mut self, mode: SelectionMode) -> Self {
        self.selection_mode = mode;
        self
    }

    /// Click a header to sort.
    pub fn sorting(mut self, on: bool) -> Self {
        self.sorting = on;
        self
    }

    /// The sort keys in priority order, `(column, ascending)`. Shift-click a
    /// header to add a secondary key; a lazy table's owner sorts by these
    /// when it sees [`ModelEvent::Sorted`].
    pub fn sort_keys(&self) -> &[(usize, bool)] {
        &self.sort
    }

    /// A row's drawn height: the set one at the style's font scale.
    fn row_h(&self) -> f32 {
        self.row_height * self.scale
    }

    /// Row height, px (at font scale 1).
    pub fn row_height(mut self, h: f32) -> Self {
        self.row_height = h;
        self
    }

    /// Alternate row colours (`QAbstractItemView::setAlternatingRowColors`;
    /// on by default for tables, off for trees and lists).
    pub fn alternating(mut self, on: bool) -> Self {
        self.alternating = on;
        self
    }

    /// Switch alternating row colours on a live view.
    pub fn set_alternating(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.alternating != on {
            self.alternating = on;
            cx.notify();
        }
    }

    /// Whether rows alternate their colours.
    pub fn is_alternating(&self) -> bool {
        self.alternating
    }

    /// Show the header.
    pub fn header(mut self, on: bool) -> Self {
        self.header = on;
        self
    }

    /// Grid lines between cells.
    pub fn grid(mut self, on: bool) -> Self {
        self.grid = on;
        self
    }

    /// Chevrons on top-level rows (`rootIsDecorated`).
    pub fn root_decorated(mut self, on: bool) -> Self {
        self.root_decorated = on;
        self
    }

    /// Corner radius of this view's frame, px (default: the style's
    /// `frame_radius`).
    pub fn corner_radius(mut self, r: f32) -> Self {
        self.radius = Some(r.max(0.0));
        self
    }

    /// Width of this view's scrollbars, px (default: the style's
    /// `scrollbar_width`).
    pub fn scrollbar_width(mut self, w: f32) -> Self {
        self.bar_width = Some(w.max(2.0));
        self
    }

    /// Default margins inside a cell: of an open editor (1 px; Qt gives it
    /// the whole cell, 0) and of a button delegate (`[4, 2, 4, 2]`).
    /// A column's [`Column::margin`] overrides both.
    pub fn delegate_margins(mut self, editor: impl Into<Margin>, button: impl Into<Margin>) -> Self {
        self.editor_margin = editor.into();
        self.button_margin = button.into();
        self
    }

    /// Lay the scrollbars over the content (default: the style's
    /// `scrollbar_overlay`), keeping only their slim resting width free.
    pub fn overlay_scrollbars(mut self, on: bool) -> Self {
        self.overlay = Some(on);
        self
    }

    /// When the scrollbars show: [`ScrollbarVisibility::Always`] (default)
    /// keeps them in their gutter; `Scrolling` lays them over the content
    /// only while it moves, taking no space.
    pub fn scrollbars(mut self, visibility: ScrollbarVisibility) -> Self {
        self.bar_visibility = visibility;
        self
    }

    fn bar_extent(&self, style: &LaceStyle) -> f32 {
        self.bar_width.unwrap_or(style.scrollbar_width)
    }

    /// Width a bar takes from the layout. An always-shown bar keeps its
    /// whole lane, so the cells end where the lane starts and the track's
    /// gap is the same on both sides (as in `ScrollArea`). Bars that come
    /// and go, or that are explicitly overlaid, take no space.
    fn bar_gutter(&self, style: &LaceStyle) -> f32 {

        if matches!(self.bar_visibility, ScrollbarVisibility::Scrolling | ScrollbarVisibility::Never)
            || self.overlay == Some(true)
        {
            return 0.0;
        }
        self.bar_extent(style)
    }

    /// Whether the rows overflow the viewport, so a vertical bar shows.
    fn needs_vbar(&self) -> bool {
        self.rows.len() as f32 * self.row_h() > self.viewport.1 + 0.5
    }

    /// The model.
    pub fn model(&self) -> &Entity<ItemModel> {
        &self.model
    }

    /// The selected rows.
    pub fn selection(&self) -> Vec<NodeId> {
        self.selection.iter().copied().collect()
    }

    /// The current row.
    pub fn current(&self) -> Option<NodeId> {
        self.current
    }

    /// Start with `ids` selected; the first is current.
    pub fn with_selected(mut self, ids: &[NodeId], cx: &mut Context<Self>) -> Self {
        if self.selection_mode != SelectionMode::None {
            let take = if self.selection_mode == SelectionMode::Single { 1 } else { ids.len() };
            self.selection.extend(ids.iter().take(take).copied());
        }
        self.set_current(ids.first().copied(), cx);
        self
    }

    /// Select `id` alone and make it current.
    pub fn select(&mut self, id: NodeId, cx: &mut Context<Self>) {
        self.refresh_rows(cx);
        let ix = self.rows.position(id);
        self.selection.clear();
        if self.selection_mode != SelectionMode::None {
            self.selection.insert(id);
        }
        self.anchor = ix;
        self.set_current(Some(id), cx);
        if let Some(ix) = ix {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Top);
        }
        cx.emit(ViewEvent::SelectionChanged);
        cx.notify();
    }

    fn set_current(&mut self, id: Option<NodeId>, cx: &mut Context<Self>) {
        if self.current != id {
            self.current = id;
            cx.emit(ViewEvent::CurrentChanged(id));
        }
    }

    fn column_spec(&self, ix: usize) -> Column {
        self.columns.get(ix).cloned().unwrap_or_else(|| {
            if self.mode == Mode::List {
                Column::stretch()
            } else {
                Column::default()
            }
        })
    }

    fn refresh_rows(&mut self, cx: &App) {
        let m = self.model.read(cx);
        if self.rows_rev != Some(m.revision()) {
            self.rows = if m.is_lazy() {
                RowList::Flat(m.len())
            } else {
                RowList::Listed(m.visible(self.mode != Mode::Tree))
            };
            self.rows_rev = Some(m.revision());
            self.selection.retain(|id| m.contains(*id));
            if self.current.is_some_and(|c| !m.contains(c)) {
                self.current = None;
            }
        }
    }

    // ---------------------------------------------------------------- layout

    fn measure(&self, text: &str, window: &mut Window, style: &LaceStyle) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let font = window.text_style().font();
        let run = TextRun {
            len: text.len(),
            font,
            color: gpui_kit::gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(window.text_system().layout_line(text, px(style.font_size), &[run], None).width)
    }

    /// Widths of `Contents` columns at font scale 1, cached per model
    /// revision.
    fn contents_widths(&mut self, n: usize, window: &mut Window, style: &LaceStyle, cx: &App) -> Vec<f32> {
        let rev = self.model.read(cx).revision();
        if self.content_widths.0 == rev && self.content_widths.1.len() == n {
            return self.content_widths.1.clone();
        }
        let m = self.model.read(cx);
        // Text is measured at the style's size, so back to scale 1.
        let unscale = 1.0 / self.scale.max(0.01);
        let mut out = vec![0.0; n];
        for (c, w) in out.iter_mut().enumerate() {
            if self.column_spec(c).resize != Resize::Contents {
                continue;
            }
            let head = m.headers().get(c).map(|h| h.to_string()).unwrap_or_default();
            *w = self.measure(&head, window, style) * unscale + 2.0 * CELL_PAD + 14.0;
            let decimals = match self.column_spec(c).delegate {
                Delegate::Number { decimals, .. } => Some(decimals),
                _ => None,
            };
            // A sample keeps huge models cheap.
            for (id, depth) in (0..self.rows.len().min(400)).filter_map(|i| self.rows.get(i)) {
                let text = m.value(id, c).display(decimals);
                let mut cw = self.measure(&text, window, style) * unscale + 2.0 * CELL_PAD;
                if c == 0 && self.mode == Mode::Tree {
                    cw += self.lead_width(depth, m.node(id).is_some_and(|n| n.check.is_some()));
                }
                *w = w.max(cw);
            }
            if let Delegate::Choice(_) | Delegate::Number { .. } = self.column_spec(c).delegate {
                *w += 20.0;
            }
        }
        self.content_widths = (rev, out.clone());
        out
    }

    /// Indent, chevron and check box before a tree's first cell.
    fn lead_width(&self, depth: usize, checkable: bool) -> f32 {
        let mut w = depth as f32 * INDENT;
        if self.mode == Mode::Tree && self.root_decorated {
            w += BRANCH;
        }
        if checkable {
            w += crate::controls::check::INDICATOR + 4.0;
        }
        w
    }

    fn layout_columns(&mut self, n: usize, window: &mut Window, style: &LaceStyle, cx: &App) {
        let contents = self.contents_widths(n, window, style, cx);
        if self.user_widths.len() != n {
            self.user_widths.resize(n, None);
        }
        // Nothing to scroll, nothing to reserve.
        let avail = self.body_width(style);
        // Widths are set at font scale 1 and drawn at the style's.
        let k = self.scale;
        let mut widths = vec![0.0; n];
        let mut stretch = 0;
        for (c, w) in widths.iter_mut().enumerate() {
            *w = (k * match self.column_spec(c).resize {
                Resize::Fixed(w) => w,
                Resize::Interactive(w) => self.user_widths[c].unwrap_or(w),
                Resize::Contents => contents[c],
                Resize::Stretch => {
                    stretch += 1;
                    0.0
                }
            }).max(0.0);
        }
        if stretch > 0 {
            let used: f32 = widths.iter().sum();
            let share = ((avail - used) / stretch as f32).max(60.0 * k);
            for (c, w) in widths.iter_mut().enumerate() {
                if self.column_spec(c).resize == Resize::Stretch {
                    *w = share;
                }
            }
        }
        self.column_edges.clear();
        self.column_edges.push(0.0);
        let mut edge = 0.0;
        for &width in &widths {
            edge += width;
            self.column_edges.push(edge);
        }
        self.widths = widths;
    }

    fn body_width(&self, style: &LaceStyle) -> f32 {
        (self.viewport.0 - if self.needs_vbar() { self.bar_gutter(style) } else { 0.0 }).max(0.0)
    }

    fn column_layout(&self, style: &LaceStyle) -> ColumnLayout {
        ColumnLayout::new(&self.column_edges, self.body_width(style), |c| self.columns.get(c).and_then(|c| c.pin))
    }

    fn scrolling_columns(&self, layout: &ColumnLayout) -> (Range<usize>, f32) {
        let range = layout.rendered(&self.column_edges, self.hscroll);
        let offset = self.column_edges[range.start] - self.column_edges[layout.center.start] - self.hscroll;
        (range, offset)
    }

    // ------------------------------------------------------------- selection

    fn click_row(&mut self, id: NodeId, ix: usize, ctrl: bool, shift: bool, cx: &mut Context<Self>) {
        match self.selection_mode {
            SelectionMode::None => {}
            SelectionMode::Single => {
                self.selection.clear();
                self.selection.insert(id);
                self.anchor = Some(ix);
            }
            SelectionMode::Extended => {
                if shift {
                    let a = self.anchor.unwrap_or(ix);
                    let (lo, hi) = (a.min(ix), a.max(ix));
                    if !ctrl {
                        self.selection.clear();
                    }
                    let ids = self.rows.ids(lo..=hi);
                    self.selection.extend(ids);
                } else if ctrl {
                    if !self.selection.remove(&id) {
                        self.selection.insert(id);
                    }
                    self.anchor = Some(ix);
                } else {
                    self.selection.clear();
                    self.selection.insert(id);
                    self.anchor = Some(ix);
                }
            }
        }
        self.set_current(Some(id), cx);
        cx.emit(ViewEvent::SelectionChanged);
        cx.notify();
    }

    fn move_current(&mut self, to: isize, relative: bool, shift: bool, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let here = self.current.and_then(|c| self.rows.position(c));
        let target = if relative { here.map(|h| h as isize + to).unwrap_or(0) } else { to };
        let ix = target.clamp(0, self.rows.len() as isize - 1) as usize;
        let Some((id, _)) = self.rows.get(ix) else { return };
        self.click_row(id, ix, false, shift && self.selection_mode == SelectionMode::Extended, cx);
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
    }

    fn page_rows(&self) -> isize {
        ((self.viewport.1 / self.row_h()).floor() as isize - 1).max(1)
    }

    // ----------------------------------------------------------- tree, checks

    /// Open or close a branch in a tree view. Opening an unloaded branch
    /// emits an expansion request.
    pub fn set_expanded(&mut self, id: NodeId, open: bool, cx: &mut Context<Self>) {
        self.toggle_expanded(id, Some(open), cx);
    }

    fn toggle_expanded(&mut self, id: NodeId, open: Option<bool>, cx: &mut Context<Self>) {
        if self.mode != Mode::Tree {
            return;
        }
        let event = self.model.update(cx, |m, cx| {
            let revision = m.revision();
            let event = change_expansion(m, id, open);
            if m.revision() != revision {
                cx.notify();
            }
            event
        });
        if let Some(event) = event {
            cx.emit(event);
        }
    }

    fn toggle_check(&mut self, id: NodeId, cx: &mut Context<Self>) {
        use crate::controls::CheckState as C;
        self.model.update(cx, |m, cx| {
            let Some(state) = m.node(id).and_then(|n| n.check) else { return };
            let to = if state == C::Checked { C::Unchecked } else { C::Checked };
            for (node, state) in m.set_check(id, to) {
                cx.emit(ModelEvent::Checked { node, state });
            }
            cx.notify();
        });
    }

    // ---------------------------------------------------------------- editing

    fn edit_cell(&mut self, id: NodeId, column: usize, value: Value, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| {
            if m.value(id, column) != value {
                m.set(id, column, value);
                cx.emit(ModelEvent::Edited { node: id, column });
                cx.notify();
            }
        });
    }

    /// Write a number from a slider, keeping an integer cell an integer.
    fn edit_number(&mut self, id: NodeId, column: usize, v: f64, cx: &mut Context<Self>) {
        let old = self.model.read(cx).value(id, column);
        let nv = if matches!(old, Value::Int(_)) { Value::Int(v.round() as i64) } else { Value::Float(v) };
        self.edit_cell(id, column, nv, cx);
    }

    /// Set `column` on `id` and clear it on the rows sharing its parent: a
    /// radio group per sibling set.
    fn choose_radio(&mut self, id: NodeId, column: usize, cx: &mut Context<Self>) {
        let siblings: Vec<NodeId> = {
            let m = self.model.read(cx);
            let parent = m.node(id).and_then(|n| n.parent);
            m.children(parent).to_vec()
        };
        for other in siblings {
            if other != id && self.model.read(cx).value(other, column).as_bool() {
                self.edit_cell(other, column, Value::Bool(false), cx);
            }
        }
        self.edit_cell(id, column, Value::Bool(true), cx);
    }

    /// A per-cell element id.
    fn cell_id(&self, kind: &str, column: usize, id: NodeId) -> ElementId {
        ElementId::NamedInteger(SharedString::from(format!("{}-{kind}{column}", self.id_name())), id as u64)
    }

    /// A slider delegate: the slider, then the value right-aligned.
    fn slider_cell(&self, slider: impl IntoElement, text: SharedString, style: &LaceStyle) -> AnyElement {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().flex_1().min_w_0().child(slider))
            .child(
                div()
                    .flex_none()
                    .min_w(px(style.font_size * 2.5))
                    .flex()
                    .justify_end()
                    .whitespace_nowrap()
                    .child(text),
            )
            .into_any_element()
    }

    fn can_edit(&self, id: NodeId, column: usize, cx: &App) -> bool {
        let editable = self.model.read(cx).node(id).is_some_and(|n| n.enabled && n.editable);
        editable && self.column_spec(column).delegate.editable()
    }

    /// Start editing `column` of `id` (F2, Enter, double-click).
    pub fn start_edit(&mut self, id: NodeId, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit(id, column, cx) {
            return;
        }
        self.commit_edit(window, cx);
        self.editing = Some((id, column));
        if let Delegate::Text = self.column_spec(column).delegate {
            let text = self.model.read(cx).value(id, column).display(None);
            let editor = cx.new(|cx| InputState::new(window, cx).default_value(text));
            editor.update(cx, |e, cx| e.focus(window, cx));
            self.editor_sub = Some(cx.subscribe_in(&editor, window, |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } | InputEvent::Blur => this.commit_edit(window, cx),
                _ => {}
            }));
            self.editor = Some(editor);
        }
        cx.notify();
    }

    /// Write the open editor back and close it.
    pub fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, column)) = self.editing.take() else { return };
        if let Some(editor) = self.editor.take() {
            let text = editor.read(cx).value().to_string();
            let value = self.model.read(cx).value(id, column).parse_like(&text);
            self.edit_cell(id, column, value, cx);
        }
        self.editor_sub = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Close the editor without writing.
    pub fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        self.editor = None;
        self.editor_sub = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let m = ev.keystroke.modifiers;
        if self.editing.is_some() {
            if key == "escape" {
                self.cancel_edit(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        let page = self.page_rows();
        match key {
            "up" => self.move_current(-1, true, m.shift, cx),
            "down" => self.move_current(1, true, m.shift, cx),
            "pageup" => self.move_current(-page, true, m.shift, cx),
            "pagedown" => self.move_current(page, true, m.shift, cx),
            "home" => self.move_current(0, false, m.shift, cx),
            "end" => self.move_current(isize::MAX / 2, false, m.shift, cx),
            "left" | "right" if self.mode == Mode::Tree => {
                let Some(id) = self.current else { return };
                let model = self.model.read(cx);
                let Some(node) = model.node(id) else { return };
                if key == "right" {
                    if model.has_children(id) && !node.expanded {
                        self.toggle_expanded(id, Some(true), cx);
                    } else if node.expanded && !node.children.is_empty() {
                        self.move_current(1, true, false, cx);
                    }
                } else if node.expanded {
                    self.toggle_expanded(id, Some(false), cx);
                } else if let Some(p) = node.parent {
                    self.select(p, cx);
                }
            }
            "space" => {
                if let Some(id) = self.current {
                    self.toggle_check(id, cx);
                }
            }
            "a" if (m.control || m.platform) && self.selection_mode == SelectionMode::Extended => {
                self.selection = self.rows.ids(0..=self.rows.len().saturating_sub(1)).into_iter().collect();
                cx.emit(ViewEvent::SelectionChanged);
                cx.notify();
            }
            "enter" | "f2" => {
                let Some(id) = self.current else { return };
                let col = (0..self.widths.len()).find(|&c| self.can_edit(id, c, cx));
                match col {
                    Some(c) => self.start_edit(id, c, window, cx),
                    None if key == "enter" => cx.emit(ViewEvent::Activated(id)),
                    None => {}
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    // -------------------------------------------------------------- painting

    fn row_data(&self, range: Range<usize>, cx: &App) -> Vec<RowData> {
        let m = self.model.read(cx);
        let n_rows = self.rows.len();
        (range.start.min(n_rows)..range.end.min(n_rows))
            .filter_map(|ix| {
                let (id, depth) = self.rows.get(ix)?;
                if m.is_lazy() {
                    // A row not fetched yet draws empty until it is.
                    return Some(RowData {
                        id,
                        ix,
                        depth,
                        check: None,
                        has_children: false,
                        expanded: false,
                        loading: false,
                        enabled: true,
                        editable: false,
                    });
                }
                let n = m.node(id)?;
                Some(RowData {
                    id,
                    ix,
                    depth,
                    check: n.check,
                    has_children: m.has_children(id),
                    expanded: n.expanded,
                    loading: n.expanded && m.is_loading_children(id),
                    enabled: n.enabled,
                    editable: n.editable,
                })
            })
            .collect()
    }

    /// Ask a lazy model for the rows of `range` it lacks, and a page either
    /// side, so a scroll finds them there.
    fn fetch_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> bool {
        if range.is_empty() || !self.model.read(cx).is_lazy() {
            return false;
        }
        let page = range.len().max(1);
        let want = range.start.saturating_sub(page)..range.end.saturating_add(page);
        self.model.update(cx, |m, cx| {
            let requests = m.request(want);
            let requested = !requests.is_empty();
            for r in requests {
                cx.emit(ModelEvent::FetchRows { first: r.start, count: r.len() });
            }
            requested
        })
    }

    fn report_viewport(&mut self, style: &LaceStyle, cx: &mut Context<Self>) -> bool {
        let (scroll, measured) = {
            let state = self.scroll.0.borrow();
            (state.base_handle.offset().y, state.last_item_size)
        };
        // The list's measured content height over its row count is the row
        // pitch it actually lays out; `row_h()` alone drifts from it on long
        // tables (fractional scale, rounding), which offsets every range.
        let row_height = measured
            .filter(|_| !self.rows.is_empty())
            .map(|size| size.contents.height.to_f64() / self.rows.len() as f64)
            .filter(|h| *h > 0.0)
            .unwrap_or_else(|| f64::from(self.row_h()));
        let top = (-scroll.to_f64()).max(0.0);
        let first = ((top / row_height).floor() as usize).min(self.rows.len());
        let end = if self.viewport.1 > 0.0 {
            (((top + f64::from(self.viewport.1)) / row_height).ceil() as usize).min(self.rows.len())
        } else {
            first
        };
        let rows = first..end;
        let layout = self.column_layout(style);
        let columns = layout.visible(&self.column_edges, self.hscroll.min(layout.scroll_max));
        if let Some(event) = visible_range_change(&mut self.visible_range, VisibleRange { rows: rows.clone(), columns }) {
            cx.emit(event);
        }
        // The model's pending/cache tracking also handles partial fills,
        // retries, and multiple views over the same lazy table.
        let requested = self.fetch_rows(rows.clone(), cx);
        if self.mode != Mode::Tree {
            return requested;
        }
        // Model-side expansion (including expand_all) also requests children
        // when an expanded branch comes into view.
        let model = self.model.read(cx);
        let unloaded: Vec<_> = rows.filter_map(|ix| self.rows.get(ix).map(|(id, _)| id))
            .filter(|&id| model.needs_children(id) && model.node(id).is_some_and(|node| node.expanded))
            .collect();
        for &id in &unloaded {
            self.set_expanded(id, true, cx);
        }
        requested || !unloaded.is_empty()
    }

    fn render_rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let style = cx.lace().clone();
        let pal = *style.pal(State::NORMAL);
        let grid = hsla(rules::frame_line(&style, State::NORMAL));
        let has_focus = self.focus.contains_focused(window, cx);
        let focused = has_focus && window.last_input_was_keyboard();
        let layout = self.column_layout(&style);
        let cols = self.scrolling_columns(&layout);
        // Fetch exactly what the list draws. The viewport report estimates
        // its range from the scroll offset; this one is authoritative, and
        // the model's pending set keeps the two from double-fetching.
        self.fetch_rows(range.clone(), cx);
        let data = self.row_data(range, cx);
        let mut out = Vec::with_capacity(data.len());
        for r in data {
            let selected = self.selection.contains(&r.id);
            let s = State {
                selected,
                hovered: self.hovered == Some(r.id),
                focused: focused && self.current == Some(r.id) && self.editing.is_none(),
                disabled: !r.enabled,
                ..State::NORMAL
            };
            let (fill, _) = rules::item_row(&style, s);
            let row = item_row_div(&style, s)
                .id(ElementId::NamedInteger(self.id_name(), r.id as u64))
                .aria_selected(selected)
                .when(has_focus && self.current == Some(r.id) && self.editing.is_none(), |d| d.aria_active_descendant())
                .map(|d| match self.mode {
                    Mode::Table => d.role(Role::Row).aria_row_index(r.ix + usize::from(self.header)),
                    Mode::Tree => d.role(Role::TreeItem).aria_level(r.depth + 1)
                        .when(r.has_children, |d| {
                            let (action, open) = if r.expanded {
                                (AccessibleAction::Collapse, false)
                            } else {
                                (AccessibleAction::Expand, true)
                            };
                            let view = cx.entity().downgrade();
                            d.aria_expanded(r.expanded).on_a11y_action(action, move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| this.set_expanded(r.id, open, cx));
                            })
                        })
                        .when(r.loading, |d| d.aria_description("Loading children")),
                    Mode::List => d.role(Role::ListItem).aria_position_in_set(r.ix + 1).aria_size_of_set(self.rows.len()),
                })
                .when(window.is_a11y_active(), |d| {
                    let label = self.row_label.as_ref().and_then(|label| label(r.id, cx)).unwrap_or_else(|| {
                        let value = self.model.read(cx).value(r.id, 0);
                        self.accessible_cell_label(r.id, 0, &value, &self.column_spec(0).delegate, cx)
                    });
                    d.aria_label(label)
                })
                .h(px(self.row_h()))
                .w_full()
                .flex_none()
                .relative()
                .when(fill.is_none() && self.alternating && r.ix % 2 == 1, |d| d.bg(hsla(pal.alternate_base)))
                .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                    if *h {
                        this.hovered = Some(r.id);
                    } else if this.hovered == Some(r.id) {
                        this.hovered = None;
                    }
                    cx.notify();
                }));
            // Keep an open editor mounted if its column scrolls offscreen.
            let editor = self.editing.filter(|&(id, c)| id == r.id && layout.center.contains(&c) && !cols.0.contains(&c))
                .map(|(_, c)| {
                    let x = self.column_edges[c] - self.column_edges[layout.center.start] - self.hscroll;
                    (x, self.render_cell(&r, c, self.widths[c], s, &style, grid, window, cx))
                });
            let groups = layout.groups(self.widths.len(), cols.clone(), grid, editor, |c| {
                self.render_cell(&r, c, self.widths[c], s, &style, grid, window, cx)
            });
            out.push(row.children(groups).into_any_element());
        }
        out
    }

    fn id_name(&self) -> SharedString {
        match &self.id {
            ElementId::Name(n) => n.clone(),
            _ => "item-view".into(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_cell(
        &mut self,
        r: &RowData,
        c: usize,
        w: f32,
        s: State,
        style: &LaceStyle,
        grid: gpui_kit::gpui::Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let spec = self.column_spec(c);
        let value = self.model.read(cx).value(r.id, c);
        let (id, ix) = (r.id, r.ix);
        let editing = self.editing == Some((id, c));
        let align = match spec.align {
            Align::Auto
                if (value.is_number() || matches!(spec.delegate, Delegate::Number { .. }))
                    && !matches!(spec.delegate, Delegate::Slider { .. } | Delegate::DynamicSlider(_)) =>
            {
                Align::Right
            }
            Align::Auto => Align::Left,
            a => a,
        };
        let is_button = matches!(spec.delegate, Delegate::Button(..));
        let editor_margin = spec.margin.unwrap_or(self.editor_margin);
        let button_margin = spec.margin.unwrap_or(self.button_margin);
        let editor_open =
            editing && matches!(spec.delegate, Delegate::Text | Delegate::Number { .. } | Delegate::Choice(_));
        let mut cell = div()
            .id(ElementId::NamedInteger(SharedString::from(format!("{}-c{c}", self.id_name())), id as u64))
            .map(|d| match self.mode {
                Mode::Table => d.role(Role::Cell).aria_column_index(c),
                Mode::Tree | Mode::List => d.role(Role::Group),
            })
            .when(window.is_a11y_active(), |d| d.aria_label(self.accessible_cell_label(id, c, &value, &spec.delegate, cx)))
            .w(px(w))
            .h_full()
            .flex_none()
            .flex()
            .items_center()
            // An open editor fills the cell, as Qt's updateEditorGeometry
            // sets it to the whole option.rect.
            .px(px(if editor_open || is_button { 0.0 } else { CELL_PAD * self.scale }))
            .gap(px(4. * self.scale))
            .overflow_hidden()
            .when(self.grid, |d| d.border_r_1().border_b_1().border_color(grid));

        // Tree lead: indent, chevron, check box.
        if c == 0 && self.mode == Mode::Tree {
            let branch = hsla(rules::branch(style, s));
            cell = cell.child(div().w(px(r.depth as f32 * INDENT * self.scale)).flex_none());
            if self.root_decorated || r.depth > 0 {
                let (open, k) = (r.expanded, self.scale);
                let dir = if open { Dir::Down } else { Dir::Right };
                let chevron = div()
                    .id(ElementId::NamedInteger(SharedString::from(format!("{}-br", self.id_name())), id as u64))
                    .w(px(BRANCH * self.scale))
                    .h_full()
                    .flex_none()
                    .when(r.has_children, |d| {
                        d.child(glyph::painter(move |b, window, _| glyph::paint_chevron_at(window, b, dir, branch, 0.0, k)))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_expanded(id, None, cx);
                            }))
                    });
                cell = cell.child(chevron);
            }
            if let Some(check) = r.check {
                let cs = State {
                    checked: check == crate::controls::CheckState::Checked,
                    partial: check == crate::controls::CheckState::Partial,
                    disabled: s.disabled,
                    ..State::NORMAL
                };
                cell = cell.child(
                    div()
                        .id(ElementId::NamedInteger(SharedString::from(format!("{}-ck", self.id_name())), id as u64))
                        .flex_none()
                        .child(check_indicator(style, cs, crate::controls::check::INDICATOR * self.scale))
                        .when(r.enabled, |d| {
                            d.on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_check(id, cx);
                            }))
                        }),
                );
            }
        }

        let content: AnyElement = match (&spec.delegate, editing) {
            (Delegate::Text, true) => match &self.editor {
                Some(e) => div().flex_1().h_full().child(LineEdit::new(ElementId::Name("cell-editor".into()), e).fill_with(editor_margin)).into_any_element(),
                None => div().into_any_element(),
            },
            (Delegate::Number { min, max, step, decimals }, true) => div()
                .flex_1()
                .h_full()
                .child(
                    SpinBox::new(ElementId::Name("cell-spin".into()), value.as_f64().unwrap_or(0.0))
                        .range(*min, *max)
                        .step(*step)
                        .decimals(*decimals)
                        .fill_with(editor_margin)
                        .on_change(cx.processor(move |this, v: f64, _, cx| {
                            let old = this.model.read(cx).value(id, c);
                            let nv = if matches!(old, Value::Int(_)) { Value::Int(v.round() as i64) } else { Value::Float(v) };
                            this.edit_cell(id, c, nv, cx);
                        })),
                )
                .into_any_element(),
            (Delegate::Choice(choices), true) => {
                let current = choices.iter().position(|ch| *ch == value.display(None));
                let list = choices.clone();
                div()
                    .flex_1()
                    .h_full()
                    .child(
                        ComboBox::new(ElementId::Name("cell-combo".into()), choices.iter().cloned())
                            .selected(current)
                            .fill_with(editor_margin)
                            .on_select(cx.processor(move |this, i: usize, window, cx| {
                                this.edit_cell(id, c, Value::Text(list[i].clone()), cx);
                                this.editing = None;
                                this.focus.focus(window, cx);
                            })),
                    )
                    .into_any_element()
            }
            (Delegate::Check, _) => {
                let on = value.as_bool();
                let cs = State { checked: on, disabled: s.disabled || !r.editable, ..State::NORMAL };
                div()
                    .id(ElementId::NamedInteger(SharedString::from(format!("{}-bk{c}", self.id_name())), id as u64))
                    .flex_1()
                    .flex()
                    .justify_center()
                    .child(check_indicator(style, cs, crate::controls::check::INDICATOR * self.scale))
                    .when(r.enabled && r.editable, |d| {
                        d.on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.edit_cell(id, c, Value::Bool(!on), cx);
                        }))
                    })
                    .into_any_element()
            }
            (Delegate::Switch, _) => {
                let on = value.as_bool();
                div()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .child(
                        Switch::new(self.cell_id("sw", c, id))
                            .checked(on)
                            .disabled(s.disabled || !r.editable)
                            .on_change(cx.processor(move |this, v: bool, _, cx| this.edit_cell(id, c, Value::Bool(v), cx))),
                    )
                    .into_any_element()
            }
            (Delegate::Toggle(label), _) => {
                let on = value.as_bool();
                let view = cx.entity().downgrade();
                div()
                    .flex_1()
                    .h_full()
                    .child(
                        PushButton::new(self.cell_id("tg", c, id), label.clone())
                            .checked(on)
                            .fill_with(button_margin)
                            .disabled(s.disabled || !r.editable)
                            .on_click(move |_, cx| {
                                view.update(cx, |this, cx| this.edit_cell(id, c, Value::Bool(!on), cx)).ok();
                            }),
                    )
                    .into_any_element()
            }
            (Delegate::Radio, _) => {
                let on = value.as_bool();
                let cs = State { checked: on, disabled: s.disabled || !r.editable, ..State::NORMAL };
                div()
                    .id(self.cell_id("rd", c, id))
                    .flex_1()
                    .flex()
                    .justify_center()
                    .child(radio_indicator(style, cs, crate::controls::check::INDICATOR * self.scale))
                    .when(r.enabled && r.editable, |d| {
                        d.on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.choose_radio(id, c, cx);
                        }))
                    })
                    .into_any_element()
            }
            (Delegate::Slider { min, max, step, decimals }, _) => {
                let v = value.as_f64().unwrap_or(*min);
                self.slider_cell(
                    Slider::new(self.cell_id("sl", c, id), v)
                        .range(*min, *max)
                        .steps(*step, *step * 10.0)
                        .selected(s.selected)
                        .disabled(s.disabled || !r.editable)
                        .on_change(cx.processor(move |this, v: f64, _, cx| this.edit_number(id, c, v, cx))),
                    value.display(Some(*decimals)),
                    style,
                )
            }
            (Delegate::DynamicSlider(range), _) => {
                let v = value.as_f64().unwrap_or(0.0);
                self.slider_cell(
                    DynamicSlider::new(self.cell_id("ds", c, id), v)
                        .range(*range)
                        .selected(s.selected)
                        .disabled(s.disabled || !r.editable)
                        .on_change(cx.processor(move |this, v: f64, _, cx| this.edit_number(id, c, v, cx))),
                    value.display(Some(range.decimals)),
                    style,
                )
            }
            (Delegate::Progress(max), _) => {
                let v = value.as_f64().unwrap_or(0.0);
                let label = progress_label(v, *max);
                let h = (self.row_h() - 8.0 * self.scale).max(4.0);
                let ps = State { disabled: s.disabled, ..State::NORMAL };
                let (fill, ink) = progress_colors(style, ps);
                // One label colour that reads on both the fill and the track,
                // so no clip edge can cut through the digits.
                div()
                    .flex_1()
                    .relative()
                    .h(px(h))
                    .child(ProgressBar::new(v).range(0.0, *max).thickness(h).disabled(s.disabled).fill(fill))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(hsla(ink))
                            .child(label),
                    )
                    .into_any_element()
            }
            (Delegate::Button(label, f), _) => {
                let f = f.clone();
                // Qt paints a button delegate into option.rect less a small margin.
                div()
                    .flex_1()
                    .h_full()
                    .child(
                        PushButton::new(
                            ElementId::NamedInteger(SharedString::from(format!("{}-bt{c}", self.id_name())), id as u64),
                            label.clone(),
                        )
                        .fill_with(button_margin)
                        .disabled(s.disabled)
                        .on_click(move |window, cx| f(id, window, cx)),
                    )
                    .into_any_element()
            }
            (Delegate::Custom(f), _) => {
                let ctx = CellCtx { node: id, column: c, value: &value, selected: s.selected, enabled: r.enabled, style };
                div().flex_1().min_w_0().child(f(&ctx, window, cx)).into_any_element()
            }
            (d, _) => {
                let decimals = match d {
                    Delegate::Number { decimals, .. } => Some(*decimals),
                    _ => None,
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(align == Align::Right, |d| d.justify_end())
                    .when(align == Align::Center, |d| d.justify_center())
                    .overflow_hidden()
                    .whitespace_nowrap()
                    // Too long for its column, it elides (Qt's
                    // `Qt::ElideRight`), not cut off mid-glyph.
                    .text_ellipsis()
                    .child(div().min_w_0().overflow_hidden().child(value.display(decimals)))
                    .into_any_element()
            }
        };
        cell = cell.child(content).when(r.loading && c == 0 && self.mode == Mode::Tree, |d| {
            d.child(div().flex_none().opacity(0.7).child("Loading…"))
        });

        // Press selects; a double press edits or activates.
        cell.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                this.focus.focus(window, cx);
                if this.editing.is_some_and(|e| e != (id, c)) {
                    this.commit_edit(window, cx);
                }
                if ev.click_count >= 2 {
                    if this.can_edit(id, c, cx) {
                        this.start_edit(id, c, window, cx);
                        // Keeps the view's own focus-on-press from taking focus back.
                        window.prevent_default();
                    } else {
                        if this.mode == Mode::Tree {
                            this.toggle_expanded(id, None, cx);
                        }
                        cx.emit(ViewEvent::Activated(id));
                    }
                } else {
                    let m = ev.modifiers;
                    this.click_row(id, ix, m.control || m.platform, m.shift, cx);
                }
            }),
        )
        .into_any_element()
    }

    fn render_header(&mut self, style: &LaceStyle, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let layout = self.column_layout(style);
        let line = hsla(rules::header(style, State::NORMAL).line);
        let groups = layout.groups(self.widths.len(), self.scrolling_columns(&layout), line, None, |c| {
            let w = self.widths[c];
            let pinned_right = c >= layout.center.end;
            let sid = ElementId::NamedInteger(SharedString::from(format!("{}-h", self.id_name())), c as u64);
            let ix = Interaction::new(sid.clone(), window, cx);
            let mut s = ix.state(window, cx);
            s.hovered &= self.sorting;
            let key = self.sort.iter().position(|(sc, _)| *sc == c);
            let sort = key.map(|k| if self.sort[k].1 { Sort::Ascending } else { Sort::Descending });
            // With several keys, number each sorted header by its priority.
            let rank = key.filter(|_| self.sort.len() > 1).map(|k| k + 1);
            let title = self.model.read(cx).headers().get(c).cloned().unwrap_or_default();
            let resizable = matches!(self.column_spec(c).resize, Resize::Interactive(_));
            let section = header_section(style, s, title, sort)
                .when_some(rank, |d, rank| {
                    d.child(div().flex_none().text_size(px(style.font_size * 0.75)).child(rank.to_string()))
                })
                .id(sid)
                .when(self.mode == Mode::Table, |d| d.role(Role::ColumnHeader).aria_column_index(c))
                .w(px(w))
                .flex_none()
                .relative()
                .when(self.sorting, |d| {
                    d.on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        // The release after a resize drag is no click.
                        if let ClickEvent::Mouse(m) = ev
                            && f32::from(m.up.position.x - m.down.position.x).abs() > 3.0
                        {
                            return;
                        }
                        let (c, asc) = next_sort(&mut this.sort, c, ev.modifiers().shift);
                        let keys = this.sort.clone();
                        this.model.update(cx, |m, cx| {
                            m.sort_by(&keys);
                            cx.emit(ModelEvent::Sorted { column: c, ascending: asc });
                            cx.notify();
                        });
                    }))
                })
                .when(resizable, |d| {
                    d.child(
                        div()
                            .id(ElementId::NamedInteger(SharedString::from(format!("{}-grip", self.id_name())), c as u64))
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .when_else(pinned_right, |d| d.left_0(), |d| d.right_0())
                            .w(px(GRIP))
                            .cursor_col_resize()
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                let w = this.widths.get(c).copied().unwrap_or(100.0);
                                this.resizing = Some((c, f32::from(ev.position.x), w, pinned_right));
                            })),
                    )
                });
            ix.bind(section, !self.sorting).into_any_element()
        });
        div().relative().w_full().h(px(style.control_height)).min_w_0().overflow_hidden().flex_none().flex()
            .id("header")
            .when(self.mode == Mode::Table, |d| d.role(Role::Row).aria_row_index(0))
            .child(header_section(style, State::NORMAL, SharedString::default(), None).absolute().inset_0().map(|d| {
                let r = px((self.radius.unwrap_or(style.frame_radius) - 1.0).max(0.0));
                if self.header_beside_lane { d.rounded_tl(r) } else { d.rounded_t(r) }
            }))
            .children(groups)
            .into_any_element()
    }
}

impl Render for ItemView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.lace().clone();
        let pal = *style.pal(State::NORMAL);
        self.scale = style.font_scale;
        self.refresh_rows(cx);
        // A table with no headers and no rows has no columns: its header is
        // a bare band, as a QTableView over an empty model draws it.
        let n = {
            let m = self.model.read(cx);
            if self.mode == Mode::Table && m.headers().is_empty() && self.rows.is_empty() {
                0
            } else {
                m.column_count()
            }
        };
        self.layout_columns(n, window, &style, cx);
        let extent = self.bar_extent(&style);
        let gutter = self.bar_gutter(&style);
        let layout = self.column_layout(&style);
        let max_h = layout.scroll_max;
        self.hscroll = self.hscroll.clamp(0.0, max_h);

        let rows = self.rows.len();
        let list = uniform_list(self.id.clone(), rows, cx.processor(|this, range, window, cx| this.render_rows(range, window, cx)))
            .track_scroll(&self.scroll)
            .size_full();

        let base = self.scroll.0.borrow().base_handle.clone();
        let (off, max) = (base.offset(), base.max_offset());
        let show_bars = match self.bar_visibility {
            ScrollbarVisibility::Always | ScrollbarVisibility::Hover => true,
            ScrollbarVisibility::Never => false,
            ScrollbarVisibility::Scrolling => {
                let now = std::time::Instant::now();
                let cur = (f32::from(off.y), self.hscroll);
                if cur != self.bar_last {
                    self.bar_last = cur;
                    self.bar_moved = Some(now);
                    let delay = std::time::Duration::from_millis(SCROLLING_LINGER_MS + 20);
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(delay).await;
                        this.update(cx, |_, cx| cx.notify()).ok();
                    })
                    .detach();
                }
                self.bar_moved.is_some_and(|t| now.duration_since(t).as_millis() < u128::from(SCROLLING_LINGER_MS))
            }
        };
        // Bars that come and go fade in and out.
        let bar_opacity = if self.bar_visibility == ScrollbarVisibility::Scrolling {
            let (op, running) = self.bar_fade.step(show_bars);
            if running {
                window.request_animation_frame();
            }
            op
        } else {
            1.0
        };
        let show_bars = bar_opacity > 0.0;
        let vbar = Scrollbar::new(
            ElementId::Name(format!("{}-vsb", self.id_name()).into()),
            f64::from(-f32::from(off.y)),
            f64::from(f32::from(max.y)),
            f64::from(self.viewport.1),
        )
        .vertical()
        .width(extent)
        .on_scroll({
            let base = base.clone();
            cx.processor(move |_, v: f64, _, cx| {
                base.set_offset(point(base.offset().x, px(-(v as f32))));
                cx.notify();
            })
        });
        let hbar = (show_bars && max_h > 0.5).then(|| {
            Scrollbar::new(
                ElementId::Name(format!("{}-hsb", self.id_name()).into()),
                self.hscroll as f64,
                max_h as f64,
                layout.center_width as f64,
            )
            .width(extent)
            .on_scroll(cx.processor(|this, v: f64, _, cx| {
                this.hscroll = v as f32;
                cx.notify();
            }))
        });
        // Each bar sits in a strip as wide as its gutter, anchored to the
        // far edge and reaching back over the content as it grows.
        // Bars sit in their lanes as before; along their length they keep
        // half a corner radius clear of each rounded frame corner.
        let edge = (self.radius.unwrap_or(style.frame_radius) * 0.5).round();
        let vbar_shown = show_bars && self.needs_vbar();
        let has_hbar = hbar.is_some();
        let hbar = hbar.map(|bar| {
            // Off the frame's left edge by `edge` too, unless pinned columns
            // already hold it away.
            let left = layout.left_width.max(edge);
            let right_end = layout.left_width + layout.center_width - if vbar_shown { 0.0 } else { edge };
            let w = (right_end - left).max(0.0);
            div()
                .relative()
                .flex_none()
                .h(px(gutter))
                .opacity(bar_opacity)
                .child(div().absolute().left(px(left)).w(px(w))
                    .bottom_0().h(px(extent)).child(bar))
        });
        // Above a horizontal bar the vertical one runs down to its strip, so
        // the corner gap matches the gaps along the frame.
        let vbar_bottom = if has_hbar { 0.0 } else { edge };
        let vbar = div()
            .relative()
            .flex_none()
            .w(px(gutter))
            .h_full()
            .opacity(bar_opacity)
            .child(div().absolute().top(px(edge)).bottom(px(vbar_bottom)).right_0().w(px(extent)).child(vbar));

        self.header_beside_lane = show_bars && self.needs_vbar();
        let header = (self.header && self.mode != Mode::List)
            .then(|| self.render_header(&style, window, cx))
            .map(|h| div().w_full().flex_none().child(h));
        let measure = cx.entity().downgrade();
        // The list area no longer holds the bar lane: report the width with
        // the lane, as the viewport math expects.
        let lane_w = if show_bars && self.needs_vbar() { gutter } else { 0.0 };
        let measure_style = style.clone();
        let body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .child(div().flex_1().min_w_0().h_full().child(list))
            .child(
                canvas(
                    move |b, window, cx| {
                        let size = (f32::from(b.size.width) + lane_w, f32::from(b.size.height));
                        let changed = measure
                            .update(cx, |this, cx| {
                                let changed =
                                    (this.viewport.0 - size.0).abs() > 0.5 || (this.viewport.1 - size.1).abs() > 0.5;
                                if changed {
                                    this.viewport = size;
                                    cx.notify();
                                }
                                // This canvas follows the list in prepaint, after GPUI
                                // applies its scroll offset and measures the viewport.
                                this.report_viewport(&measure_style, cx) || changed
                            })
                            .unwrap_or(false);
                        // A notify raised mid-draw is dropped. Request another
                        // frame after a resize or synchronous load response.
                        if changed {
                            window.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                let d = ev.delta.pixel_delta(px(20.));
                let dx = f32::from(d.x);
                if dx.abs() > 0.0 {
                    this.hscroll = (this.hscroll - dx).clamp(0.0, max_h);
                    cx.notify();
                }
            }));

        // Column resize drags anywhere in the window.
        let drag = cx.entity().downgrade();
        let tracker = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let mv = drag.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let _ = mv.update(cx, |this, cx| {
                        if let Some((c, x0, w0, pinned_right)) = this.resizing {
                            if !ev.dragging() {
                                this.resizing = None;
                                return;
                            }
                            let dx = f32::from(ev.position.x) - x0;
                            let w = (w0 + if pinned_right { -dx } else { dx }).max(MIN_COLUMN * this.scale);
                            if this.user_widths.len() <= c {
                                this.user_widths.resize(c + 1, None);
                            }
                            this.user_widths[c] = Some(w / this.scale.max(0.01));
                            cx.notify();
                        }
                    });
                });
                let up = drag.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    let _ = up.update(cx, |this, _| this.resizing = None);
                });
            },
        )
        .absolute()
        .size_full();

        let radius = self.radius.unwrap_or(style.frame_radius);
        let focused = self.focus.contains_focused(window, cx);
        let line = if focused && window.last_input_was_keyboard() {
            rules::field(&style, State::focused()).line
        } else {
            // A step stronger than a plain frame: rows and header run to
            // the edge, so the line alone marks the view's outline.
            Some(crate::style::paint::mix(rules::frame_line(&style, State::NORMAL), pal.text, 0.12))
        };
        div()
            .id(self.id.clone())
            .map(|d| match self.mode {
                Mode::Table => d.role(Role::Table)
                    .aria_row_count(rows + usize::from(self.header)).aria_column_count(n),
                Mode::Tree => d.role(Role::Tree),
                Mode::List => d.role(Role::List),
            })
            .key_context("ItemView")
            .track_focus(&self.focus)
            .tab_stop(true)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(hsla(pal.base))
            .text_color(hsla(pal.text))
            .text_size(px(style.font_size))
            .border_1()
            .border_color(hsla(line.unwrap_or(pal.base)))
            .rounded(px(radius))
            .on_key_down(cx.listener(Self::on_key))
            .child(
                // The vertical bar's lane runs the full height, beside the
                // header as well as the rows.
                div().flex_1().min_h_0().flex()
                    .child(div().flex_1().min_w_0().flex().flex_col().children(header).child(body))
                    .when(show_bars && self.needs_vbar(), |d| d.child(vbar)),
            )
            .children(hbar)
            .child(tracker)
    }
}

fn progress_label(value: f64, max: f64) -> SharedString {
    let fraction = (value / max.max(f64::EPSILON)).clamp(0.0, 1.0) as f32;
    format!("{:.0}%", 100.0 * fraction).into()
}

/// OKLCH lightness step that tones an embedded progress fill.
const PROGRESS_TONE: f64 = 0.10;

/// The toned fill of an embedded progress bar, and one label colour that
/// reads on both that fill and the track.
///
/// The accent sinks 10 % toward a dark theme's background (darker) or a
/// light theme's (brighter), flipping when that would push it past a
/// usable lightness.
fn progress_colors(style: &LaceStyle, s: State) -> (lace_gpui::color::Rgba, lace_gpui::color::Rgba) {
    use lace_gpui::color;
    let pal = style.pal(s);
    let accent = crate::style::paint::accent(style, s);
    let l = color::to_oklch(accent).0;
    let mut dl = if color::is_dark(pal.window) { -PROGRESS_TONE } else { PROGRESS_TONE };
    if !(0.25..=0.92).contains(&(l + dl)) {
        dl = -dl;
    }
    let fill = color::step(accent, dl);
    let track = rules::track(style, s);
    let worst = |c| color::contrast_ratio(c, fill).min(color::contrast_ratio(c, track));
    let ink = [pal.text, pal.highlighted_text]
        .into_iter()
        .max_by(|a, b| worst(*a).total_cmp(&worst(*b)))
        .unwrap_or(pal.text);
    (fill, ink)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_intersections_use_half_open_edges() {
        let edges = [0., 40., 75., 100., 160.];
        assert_eq!(intersecting_columns(&edges, -64., 1.), 0..1);
        assert_eq!(intersecting_columns(&edges, 40., 100.), 1..3);
        assert_eq!(intersecting_columns(&edges, 41., 101.), 1..4);
        assert_eq!(intersecting_columns(&edges, 75., 75.), 2..2);
        assert_eq!(intersecting_columns(&edges, 200., 300.), 4..4);
        assert_eq!(intersecting_columns(&[0.], 0., 100.), 0..0);
    }

    #[test]
    fn pins_reserve_space_at_the_edges_and_only_contiguous_pins_count() {
        let edges = [0., 50., 150., 250., 350., 425.];
        let pins = [Some(Pin::Left), None, Some(Pin::Left), None, Some(Pin::Right)];
        let layout = ColumnLayout::new(&edges, 245., |c| pins[c]);
        assert_eq!(layout.center, 1..4);
        assert_eq!((layout.left_width, layout.center_width, layout.right_width), (50., 120., 75.));
        assert_eq!(layout.scroll_max, 180.);
        assert_eq!(layout.rendered(&edges, 0.), 1..3);
        assert_eq!(layout.rendered(&edges, 180.), 2..4);
        assert_eq!(layout.visible(&edges, 180.), 2..4);
        assert_eq!(layout.visible(&edges, 100.), 2..4);

        let narrow = ColumnLayout::new(&edges, 70., |c| pins[c]);
        assert_eq!((narrow.left_width, narrow.center_width, narrow.right_width), (50., 0., 20.));
        assert_eq!(narrow.rendered(&edges, 0.), 1..1);
        assert_eq!(narrow.visible(&edges, 0.), 1..1);
        let all_pinned = ColumnLayout::new(&edges, 500., |_| Some(Pin::Right));
        assert!(all_pinned.rendered(&edges, 0.).is_empty());
        assert_eq!(all_pinned.scroll_max, 0.);
    }

    #[test]
    fn header_clicks_build_sort_keys() {
        let mut keys = Vec::new();
        // Plain clicks: one key, flipped when it already leads ascending.
        assert_eq!(next_sort(&mut keys, 2, false), (2, true));
        assert_eq!(next_sort(&mut keys, 2, false), (2, false));
        assert_eq!(next_sort(&mut keys, 2, false), (2, true));
        // Shift adds keys in order, and flips an existing one in place.
        assert_eq!(next_sort(&mut keys, 0, true), (0, true));
        assert_eq!(next_sort(&mut keys, 5, true), (5, true));
        assert_eq!(next_sort(&mut keys, 0, true), (0, false));
        assert_eq!(keys, vec![(2, true), (0, false), (5, true)]);
        // A plain click on any column starts over with that column alone.
        assert_eq!(next_sort(&mut keys, 0, false), (0, true));
        assert_eq!(keys, vec![(0, true)]);
    }

    #[test]
    fn visible_range_is_emitted_once_and_changes_on_either_axis() {
        let mut last = None;
        let mut next = VisibleRange { rows: 0..4, columns: 1..5 };
        assert_eq!(visible_range_change(&mut last, next.clone()), Some(ViewEvent::VisibleRangeChanged {
            rows: 0..4,
            columns: 1..5,
        }));
        assert_eq!(visible_range_change(&mut last, next.clone()), None);
        next.rows = 1..5;
        assert!(visible_range_change(&mut last, next.clone()).is_some());
        next.columns = 2..6;
        assert!(visible_range_change(&mut last, next.clone()).is_some());
        next.rows = 0..0;
        assert!(visible_range_change(&mut last, next).is_some());
    }

    #[test]
    fn expanding_a_lazy_branch_requests_once_and_applies_check_and_sort_on_fill() {
        use crate::controls::CheckState;

        let mut model = ItemModel::new(["Name"]);
        let branch = model.add_row(None, vec!["branch".into()]);
        model.set_checkable(branch, Some(CheckState::Unchecked));
        assert!(model.mark_children_unloaded(branch));
        assert!(model.has_children(branch));
        assert_eq!(change_expansion(&mut model, branch, Some(true)), Some(ViewEvent::ExpandRequested(branch)));
        assert!(model.is_loading_children(branch));
        assert_eq!(change_expansion(&mut model, branch, Some(false)), None);
        assert_eq!(change_expansion(&mut model, branch, Some(true)), None);
        model.set_check(branch, CheckState::Checked);
        model.sort(0, true);

        let b = model.add_row(Some(branch), vec!["b".into()]);
        let a = model.add_row(Some(branch), vec!["a".into()]);
        model.set_checkable(a, Some(CheckState::Unchecked));
        model.set_checkable(b, Some(CheckState::Unchecked));
        model.finish_children(branch);
        assert!(!model.is_loading_children(branch));
        assert_eq!(model.visible(false), vec![(branch, 0), (a, 1), (b, 1)]);
        assert_eq!(model.node(a).unwrap().check, Some(CheckState::Checked));
        assert_eq!(model.node(b).unwrap().check, Some(CheckState::Checked));
        assert_eq!(change_expansion(&mut model, branch, Some(true)), None);

        assert!(model.mark_children_unloaded(a));
        assert_eq!(change_expansion(&mut model, a, Some(true)), Some(ViewEvent::ExpandRequested(a)));
        model.finish_children(a);
        assert!(!model.has_children(a));
        assert!(!model.is_loading_children(a));
    }
}

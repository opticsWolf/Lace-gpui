//! A wide lazy table alongside a tree that loads children on expansion.
//!
//! The model knows only its size. As the view scrolls it asks for the rows
//! it is about to draw (`ModelEvent::FetchRows`), and the owner answers with
//! `fill_rows`. Scroll the table in either direction to see visible ranges
//! in the console. Expand the tree's branch to see its loading state.
//!
//! ```text
//! cargo run -p lace-widgets --example lazy_table [theme]
//! ```

use std::time::Duration;

use gpui_kit::TaskExt as _;
use gpui_kit::gpui::{
    div, point, px, size, App, AppContext, Bounds, Context, Entity, IntoElement, ParentElement, Render, Styled,
    Subscription, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use lace_widgets::controls::CheckState;
use lace_widgets::views::{Column, ItemModel, ItemView, Mode, ModelEvent, Pin, SelectionMode, Value, ViewEvent};

const ROWS: usize = 1_000_000;
const COLUMNS: usize = 200;

struct Demo {
    table: Entity<ItemView>,
    tree: Entity<ItemView>,
    _subscriptions: [Subscription; 3],
}

/// Row `r`'s cells.
fn row(r: usize) -> Vec<Value> {
    let mut values = Vec::with_capacity(COLUMNS);
    values.push(Value::from(r));
    values.extend((1..COLUMNS - 1).map(|c| Value::from(r * c)));
    values.push(format!("sample {r}").into());
    values
}

impl Demo {
    fn new(cx: &mut Context<Self>) -> Self {
        let headings = ["Row".to_owned()].into_iter()
            .chain((1..COLUMNS - 1).map(|c| format!("Column {c}")))
            .chain(["Label".to_owned()]);
        let model = cx.new(|_| ItemModel::lazy_table(headings, ROWS));
        let fetch = cx.subscribe(&model, |_, model, ev: &ModelEvent, cx| {
            if let ModelEvent::FetchRows { first, count } = *ev {
                println!("fetch rows {first}..{}", first + count);
                model.update(cx, |m, cx| {
                    m.fill_rows(first, (first..first + count).map(row).collect());
                    cx.notify();
                });
            }
        });
        let table = cx.new(|cx| {
            ItemView::new(&model, Mode::Table, cx)
                .selection_mode(SelectionMode::Extended)
                .column(0, Column::interactive(80.).pin(Pin::Left))
                .column(COLUMNS - 1, Column::interactive(125.).pin(Pin::Right))
        });
        let visible = cx.subscribe(&table, |_, _, ev: &ViewEvent, _| {
            if let ViewEvent::VisibleRangeChanged { rows, columns } = ev {
                println!("visible rows {rows:?}, unpinned columns {columns:?}");
            }
        });

        let tree_model = cx.new(|_| {
            let mut model = ItemModel::new(["Expand to fetch children"]);
            let branch = model.add_row(None, vec!["Project files".into()]);
            model.set_checkable(branch, Some(CheckState::Unchecked));
            model.mark_children_unloaded(branch);
            model
        });
        let tree = cx.new(|cx| ItemView::new(&tree_model, Mode::Tree, cx).column(0, Column::stretch()).sorting(true));
        let expand = cx.subscribe(&tree, move |_, _, ev: &ViewEvent, cx| {
            let ViewEvent::ExpandRequested(branch) = *ev else { return };
            println!("fetch children of {branch}");
            let model = tree_model.downgrade();
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(650)).await;
                let _ = model.update(cx, |m, cx| {
                    if !m.is_loading_children(branch) {
                        return;
                    }
                    for name in ["src", "Cargo.toml", "README.md"] {
                        let child = m.add_row(Some(branch), vec![name.into()]);
                        m.set_checkable(child, Some(CheckState::Unchecked));
                    }
                    m.finish_children(branch);
                    cx.notify();
                    println!("loaded children of {branch}");
                });
            }).detach();
        });
        Self { table, tree, _subscriptions: [fetch, visible, expand] }
    }
}

impl Render for Demo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p(px(12.)).flex().gap(px(12.))
            .child(div().flex_1().min_w_0().h_full().child(self.table.clone()))
            .child(div().flex_none().w(px(270.)).h_full().child(self.tree.clone()))
    }
}

fn main() {
    let theme = std::env::args().nth(1).unwrap_or_else(|| "dracula".into());
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx: &mut App| {
        gpui_kit::init(cx);
        lace_gpui::skin::apply(&theme, cx);
        lace_widgets::install_preset(&theme, cx);
        let bounds = Bounds::new(point(px(40.), px(40.)), size(px(1050.), px(560.)));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("Lace lazy table and tree".into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |_, cx| cx.new(Demo::new)).detach_and_log_err(cx);
    });
}

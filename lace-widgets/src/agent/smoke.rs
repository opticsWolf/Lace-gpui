//! GPUI render / interaction smoke tests for the agent widgets.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::gpui::{
    AppContext as _, ClipboardItem, Context, Entity, Focusable as _, Image, ImageFormat,
    InteractiveElement as _, IntoElement, ListOffset, Modifiers, MouseButton, ParentElement, Render,
    ScrollDelta, ScrollEvent,
    Styled, Window, div, point, px,
};
use gpui_kit::{TestAppContext, VisualTestContext};

use super::*;

/// A debug selector built at run time (`debug_bounds` wants `'static`).
fn sel(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        assert!(crate::style::install_preset("dracula", cx));
    });
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn record<T: 'static, E: Clone + 'static>(
    entity: &Entity<T>,
    cx: &mut VisualTestContext,
) -> Rc<RefCell<Vec<E>>>
where
    T: gpui_kit::gpui::EventEmitter<E>,
{
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    cx.update(|_, cx| {
        cx.subscribe(entity, move |_, ev: &E, _| {
            sink.borrow_mut().push(ev.clone())
        })
        .detach();
    });
    log
}

// ---------------------------------------------------------------------------
// Transcript
// ---------------------------------------------------------------------------

#[gpui_kit::test]
fn transcript_message_actions_emit_for_their_entry_without_resizing_the_bubble(
    cx: &mut TestAppContext,
) {
    init(cx);
    let (view, cx) =
        cx.add_window_view(|_, cx| TranscriptView::new("transcript", cx).markdown(false));
    let events = record::<_, TranscriptEvent>(&view, cx);
    let (user, assistant, streaming, system, status, tool) = view.update(cx, |t, cx| {
        t.set_actions(
            MessageActions { copy: true, reply: true, fork: true, rewind: true },
            cx,
        );
        let user = t.push_message(Role::User, "question", cx);
        let assistant = t.push_message(Role::Assistant, "answer", cx);
        let streaming = t.push_message(Role::Assistant, "", cx);
        let system = t.push_message(Role::System, "notice", cx);
        let status = t.push_status(StatusKind::Info, "notice", cx);
        let tool = t.push_tool_call("grep", "pattern", cx);
        (user, assistant, streaming, system, status, tool)
    });
    draw(cx);

    let bubble = |cx: &mut VisualTestContext, id: EntryId| {
        cx.debug_bounds(sel(format!("transcript-message-{}", id.0)))
            .expect("message bubble")
    };
    let before = bubble(cx, user).size;
    let over = bubble(cx, user).center();
    cx.simulate_mouse_move(over, None, Modifiers::default());
    draw(cx);
    assert_eq!(bubble(cx, user).size, before, "the overlay takes no room");
    let xs: Vec<f32> = ["copy", "reply", "fork", "rewind"]
        .into_iter()
        .map(|action| {
            f32::from(
                cx.debug_bounds(sel(format!("transcript-action-{}-{action}", user.0)))
                    .unwrap_or_else(|| panic!("{action} button"))
                    .origin
                    .x,
            )
        })
        .collect();
    assert!(xs.windows(2).all(|pair| pair[0] < pair[1]), "button order: {xs:?}");
    let reply = cx
        .debug_bounds(sel(format!("transcript-action-{}-reply", user.0)))
        .unwrap();
    cx.simulate_click(reply.center(), Modifiers::default());
    draw(cx);

    let over = bubble(cx, assistant).center();
    cx.simulate_mouse_move(over, None, Modifiers::default());
    draw(cx);
    let fork = cx
        .debug_bounds(sel(format!("transcript-action-{}-fork", assistant.0)))
        .unwrap();
    cx.simulate_click(fork.center(), Modifiers::default());
    draw(cx);
    assert_eq!(
        events.borrow().as_slice(),
        [
            TranscriptEvent::Message { entry: user, action: MessageAction::Reply },
            TranscriptEvent::Message { entry: assistant, action: MessageAction::Fork },
        ]
    );

    let over = bubble(cx, streaming).center();
    cx.simulate_mouse_move(over, None, Modifiers::default());
    draw(cx);
    assert!(
        cx.debug_bounds(sel(format!("transcript-action-{}-copy", streaming.0)))
            .is_some(),
        "Copy remains while streaming"
    );
    for action in ["reply", "fork", "rewind"] {
        assert!(
            cx.debug_bounds(sel(format!("transcript-action-{}-{action}", streaming.0)))
                .is_none(),
            "{action} is hidden while streaming"
        );
    }
    for id in [system, status, tool] {
        assert!(cx.debug_bounds(sel(format!("transcript-action-{}-copy", id.0))).is_none());
    }
}

#[gpui_kit::test]
fn transcript_message_actions_are_keyboard_reachable(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) =
        cx.add_window_view(|_, cx| TranscriptView::new("transcript", cx).markdown(false));
    let events = record::<_, TranscriptEvent>(&view, cx);
    let message = view.update(cx, |t, cx| {
        t.set_actions(
            MessageActions { copy: true, reply: true, fork: true, rewind: true },
            cx,
        );
        t.push_message(Role::User, "question", cx)
    });
    draw(cx);
    let root = cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        focus
    });
    // The host's gpui-base Root turns Tab into these two focus moves.
    cx.update(|window, cx| window.focus_next(cx));
    draw(cx);
    cx.update(|window, cx| window.focus_next(cx));
    draw(cx);
    let focused = cx.update(|window, cx| window.focused(cx));
    assert!(
        focused.as_ref().is_some_and(|focus| focus != &root),
        "Tab leaves the transcript root: {focused:?}"
    );
    let reply = cx
        .debug_bounds(sel(format!("transcript-action-{}-reply", message.0)))
        .expect("Tab reaches Reply and focus reveals it");
    assert!(f32::from(reply.size.width) > 0.0 && f32::from(reply.size.height) > 0.0);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(
        events.borrow().as_slice(),
        [TranscriptEvent::Message { entry: message, action: MessageAction::Reply }]
    );
}

#[gpui_kit::test]
fn transcript_copy_puts_the_source_text_on_the_clipboard(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) =
        cx.add_window_view(|_, cx| TranscriptView::new("transcript", cx).markdown(false));
    let events = record::<_, TranscriptEvent>(&view, cx);
    let source = "**bold** and `code`\nsecond line";
    let message = view.update(cx, |t, cx| t.push_message(Role::User, source, cx));
    draw(cx);
    let bubble = cx
        .debug_bounds(sel(format!("transcript-message-{}", message.0)))
        .unwrap();
    cx.simulate_mouse_move(bubble.center(), None, Modifiers::default());
    draw(cx);
    let copy = cx
        .debug_bounds(sel(format!("transcript-action-{}-copy", message.0)))
        .unwrap();
    cx.simulate_click(copy.center(), Modifiers::default());
    draw(cx);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
        Some(source)
    );
    assert_eq!(
        events.borrow().as_slice(),
        [TranscriptEvent::Message { entry: message, action: MessageAction::Copy }]
    );
}

#[gpui_kit::test]
fn transcript_branch_gutters_draw_click_and_clear(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) =
        cx.add_window_view(|_, cx| TranscriptView::new("transcript", cx).markdown(false));
    let events = record::<_, TranscriptEvent>(&view, cx);
    let entries = view.update(cx, |t, cx| {
        (0..3)
            .map(|i| t.push_message(Role::Assistant, format!("message {i}"), cx))
            .collect::<Vec<_>>()
    });
    let branches = |n: usize| {
        (0..n)
            .map(|i| BranchLine {
                id: format!("b{i}").into(),
                label: format!("Branch {i}").into(),
                current: i == 0,
                shared: (i == 1).then_some(entries[1]),
            })
            .collect::<Vec<_>>()
    };
    view.update(cx, |t, cx| t.set_branches(branches(1), cx));
    draw(cx);
    assert!(cx.debug_bounds(sel(format!("transcript-branch-{}-0", entries[0].0))).is_none());

    view.update(cx, |t, cx| t.set_branches(branches(2), cx));
    draw(cx);
    let shared = entries[1];
    let current = cx
        .debug_bounds(sel(format!("transcript-branch-{}-0", shared.0)))
        .unwrap();
    let other = cx
        .debug_bounds(sel(format!("transcript-branch-{}-1", shared.0)))
        .unwrap();
    assert!(f32::from(other.size.width) >= 8.0);
    assert!(f32::from(other.size.height) > 0.0);
    cx.simulate_click(current.center(), Modifiers::default());
    draw(cx);
    assert!(events.borrow().is_empty(), "the shown line does not emit");
    cx.simulate_click(other.center(), Modifiers::default());
    draw(cx);
    assert_eq!(events.borrow().as_slice(), [TranscriptEvent::BranchClicked("b1".into())]);

    view.update(cx, |t, cx| t.set_branches(branches(8), cx));
    draw(cx);
    for lane in 0..6 {
        assert!(
            cx.debug_bounds(sel(format!("transcript-branch-{}-{lane}", shared.0)))
                .is_some(),
            "lane {lane}"
        );
    }
    assert!(cx.debug_bounds(sel(format!("transcript-branch-{}-6", shared.0))).is_none());
    view.update(cx, |t, cx| t.clear(cx));
    draw(cx);
    view.read_with(cx, |t, _| assert!(t.branches().is_empty()));
    assert!(cx.debug_bounds(sel(format!("transcript-branch-{}-0", shared.0))).is_none());
}

#[gpui_kit::test]
fn transcript_long_content_has_a_scrollbar_lane_and_tail_follow_recovers(
    cx: &mut TestAppContext,
) {
    init(cx);
    cx.update(|cx| {
        let mut style = cx.global::<crate::style::LaceStyle>().clone();
        style.scrollbar_width = 8.0;
        style.scrollbar_rest = 4.0;
        crate::style::install(style, cx);
    });
    let (view, cx) =
        cx.add_window_view(|_, cx| TranscriptView::new("transcript", cx).markdown(false));
    let first = view.update(cx, |t, cx| t.push_message(Role::User, "short", cx));
    for _ in 0..3 {
        draw(cx);
    }
    assert!(cx.debug_bounds("transcript-scrollbar").is_none(), "short content fits");

    let last = view.update(cx, |t, cx| {
        let mut last = first;
        for i in 0..80 {
            last = t.push_message(Role::User, format!("message {i}\n{}", "line\n".repeat(20)), cx);
        }
        last
    });
    for _ in 0..3 {
        draw(cx);
    }
    let metrics = view.read_with(cx, |t, _| {
        let list = t.list_state();
        (
            list.item_count(),
            list.max_offset_for_scrollbar(),
            list.viewport_bounds(),
        )
    });
    let bar = cx
        .debug_bounds("transcript-scrollbar")
        .unwrap_or_else(|| panic!("a scrollbar: {metrics:?}"));
    assert_eq!(f32::from(bar.size.width), 8.0, "the thin Lace lane");
    assert!(f32::from(bar.size.height) > 0.0);
    let bubble = cx
        .debug_bounds(sel(format!("transcript-message-{}", last.0)))
        .unwrap();
    assert!(bubble.right() <= bar.origin.x, "the bar has its own lane");

    let grab = point(bar.center().x, bar.origin.y + bar.size.height - px(30.));
    let away = point(grab.x, grab.y - px(100.));
    cx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_move(away, Some(MouseButton::Left), Modifiers::default());
    draw(cx);
    cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::default());
    draw(cx);
    view.read_with(cx, |t, _| assert!(!t.list_state().is_following_tail()));

    cx.simulate_mouse_down(away, MouseButton::Left, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_move(grab, Some(MouseButton::Left), Modifiers::default());
    draw(cx);
    cx.simulate_mouse_up(grab, MouseButton::Left, Modifiers::default());
    draw(cx);
    view.read_with(cx, |t, _| {
        assert!(t.list_state().is_following_tail(), "dragging back to the end follows again");
    });
    view.update(cx, |t, cx| {
        t.prepend_history(
            vec![EntryKind::Message {
                role: Role::Assistant,
                text: "older\n".repeat(20),
            }],
            cx,
        );
        t.push_message(Role::Assistant, "new tail", cx);
    });
    for _ in 0..3 {
        draw(cx);
    }
    view.read_with(cx, |t, _| assert!(t.list_state().is_following_tail()));
    assert!(cx.debug_bounds("transcript-scrollbar").is_some());

    view.update(cx, |t, cx| t.clear(cx));
    for _ in 0..3 {
        draw(cx);
    }
    assert!(cx.debug_bounds("transcript-scrollbar").is_none(), "the lane goes away");
}

#[gpui_kit::test]
fn a_picture_is_fetched_once_it_is_drawn_and_keeps_its_room(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) =
        cx.add_window_view(|_, cx| TranscriptView::new("transcript", cx).markdown(false));
    let log: Rc<RefCell<Vec<TranscriptEvent>>> = record(&view, cx);
    let picture = |key: &str| Picture {
        key: key.to_string().into(),
        name: "plot.png".into(),
        mime: "image/png".into(),
        size: 70,
        width: 400,
        height: 200,
    };
    let (message, call) = view.update(cx, |t, cx| {
        let message = t.push_message(Role::User, "", cx);
        t.set_pictures(message, vec![picture("a"), picture("a")], cx).unwrap();
        let call = t.push_tool_call("read_file", "{}", cx);
        t.set_tool_output(call, ToolOutput::inline("plot.png"), ToolStatus::Ok, cx).unwrap();
        t.set_pictures(call, vec![picture("b")], cx).unwrap();
        let status = t.push_status(StatusKind::Done, "Done", cx);
        assert!(t.set_pictures(status, vec![picture("c")], cx).is_err());
        (message, call)
    });
    draw(cx);
    draw(cx);
    let asked = |log: &Rc<RefCell<Vec<TranscriptEvent>>>| {
        let log = log.borrow();
        let keys = log.iter().filter_map(|e| match e {
            TranscriptEvent::FetchPicture(p) => Some(p.key.to_string()),
            _ => None,
        });
        keys.collect::<Vec<_>>()
    };
    assert_eq!(asked(&log), ["a"], "once for both cards; a folded call shows none");
    let bounds = |cx: &mut VisualTestContext, id: EntryId| {
        cx.debug_bounds(sel(format!("transcript-picture-{}-0", id.0))).expect("a card")
    };
    let before = bounds(cx, message).size;
    assert!((before.width / before.height - 2.0).abs() < 0.05, "{before:?}");
    view.update(cx, |t, cx| t.supply_picture("a", picture::tests::DOT.to_vec(), cx));
    draw(cx);
    assert!(view.read_with(cx, |t, _| t.has_picture("a")));
    assert_eq!(bounds(cx, message).size, before, "nothing moves as it arrives");

    view.update(cx, |t, cx| t.set_folded(call, false, cx)).unwrap();
    draw(cx);
    assert_eq!(asked(&log), ["a", "b"]);
    view.update(cx, |t, cx| t.supply_picture("b", b"no picture".to_vec(), cx));
    draw(cx);
    assert!(!view.read_with(cx, |t, _| t.has_picture("b")), "and says so in its place");
    bounds(cx, call);
}

#[gpui_kit::test]
fn a_composer_that_takes_files_hands_them_to_its_host(cx: &mut TestAppContext) {
    init(cx);
    let (composer, cx) = cx.add_window_view(|window, cx| {
        PromptComposer::new("composer", window, cx).accept_files(true)
    });
    let log: Rc<RefCell<Vec<ComposerEvent>>> = record(&composer, cx);
    draw(cx);
    let attach = cx.debug_bounds("composer-attach").expect("the button");
    cx.simulate_click(attach.center(), Modifiers::default());
    let image = Image::from_bytes(
        ImageFormat::Png,
        picture::tests::DOT.to_vec(),
    );
    cx.update(|window, cx| {
        composer.focus_handle(cx).focus(window, cx);
        cx.write_to_clipboard(ClipboardItem::new_image(&image));
    });
    draw(cx);
    cx.dispatch_action(gpui_kit::component::input::Paste);
    let image = std::sync::Arc::new(image);
    assert_eq!(
        *log.borrow(),
        [ComposerEvent::AttachRequested, ComposerEvent::PicturePasted(image.clone())]
    );
    composer.update(cx, |c, cx| {
        c.add_attachment(Attachment::new("a", "dot.png").thumbnail(image), cx);
    });
    draw(cx);
    // Text is pasted as ever.
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("hi".into())));
    cx.dispatch_action(gpui_kit::component::input::Paste);
    assert_eq!(composer.read_with(cx, |c, cx| c.text(cx)), "hi");
    assert_eq!(log.borrow().len(), 2);
}

#[gpui_kit::test]
fn transcript_renders_every_entry_kind_and_streams_byte_exact(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) =
        cx.add_window_view(|_, cx| TranscriptView::new("transcript", cx).markdown(false));
    let (user, reply) = view.update(cx, |t, cx| {
        let user = t.push_message(Role::User, "Find the bug", cx);
        let empty_user = t.push_message(Role::User, "", cx);
        assert!(
            !t.model().entry(empty_user).unwrap().streaming,
            "empty user message is not marked streaming"
        );
        let call = t.push_tool_call("grep", "a", cx);
        t.append_delta(call, "b", cx).unwrap();
        assert!(
            !t.model().entry(call).unwrap().streaming,
            "tool call args delta keeps streaming consistent"
        );
        let reply = t.push_message(Role::Assistant, "", cx);
        t.push_citations(vec![Citation::new("lib.rs", "src/lib.rs")], cx);
        t.push_status(StatusKind::Interrupted, "Interrupted", cx);
        assert!(t.prepend_history(Vec::new(), cx).is_empty());
        (user, reply)
    });
    draw(cx);

    // 10,000 deltas, coalesced 100 to a frame as a host does at ≤ 30 Hz
    // (the test window draws after every update).
    let mut expected = String::new();
    for frame in 0..100 {
        let deltas: Vec<String> = (0..100)
            .map(|k| {
                let i = frame * 100 + k;
                // Prose-like: a line break every eight deltas.
                if i % 8 == 7 {
                    format!("tök{i}\n")
                } else {
                    format!("tök{i} ")
                }
            })
            .collect();
        for d in &deltas {
            expected.push_str(d);
        }
        view.update(cx, |t, cx| {
            for d in &deltas {
                t.append_delta(reply, d, cx).unwrap();
            }
        });
        draw(cx);
    }
    view.update(cx, |t, cx| t.finish(reply, cx)).unwrap();
    draw(cx);

    view.read_with(cx, |t, _| {
        assert_eq!(t.model().len(), 6);
        assert_eq!(
            t.list_state().item_count(),
            6,
            "rows are spliced in, never rebuilt"
        );
        let Some(Entry {
            kind: EntryKind::Message { text, .. },
            streaming,
            ..
        }) = t.model().entry(reply)
        else {
            panic!("reply is a message")
        };
        assert_eq!(text.as_bytes(), expected.as_bytes());
        assert!(!streaming);
        assert!(t.model().entry(user).is_some());
    });

    let older = view.update(cx, |t, cx| {
        t.prepend_history(
            vec![EntryKind::Message {
                role: Role::System,
                text: "Earlier".into(),
            }],
            cx,
        )
    });
    draw(cx);
    view.read_with(cx, |t, _| {
        assert_eq!(t.list_state().item_count(), 7);
        assert_eq!(t.model().index_of(older[0]), Some(0));
        assert_eq!(t.model().index_of(user), Some(1));
    });

    view.update(cx, |t, cx| t.clear(cx));
    draw(cx);
    view.read_with(cx, |t, _| assert_eq!(t.list_state().item_count(), 0));
}

#[gpui_kit::test]
fn transcript_asks_for_older_entries_near_its_first(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) =
        cx.add_window_view(|_, cx| TranscriptView::new("transcript", cx).markdown(false));
    let log = record::<_, TranscriptEvent>(&view, cx);
    let page = |name: &str| -> Vec<EntryKind> {
        (0..50)
            .map(|i| EntryKind::Message {
                role: Role::Assistant,
                text: format!("{name} {i}"),
            })
            .collect()
    };
    let asked = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            draw(cx);
        }
        std::mem::take(&mut *log.borrow_mut()).len()
    };
    view.update(cx, |t, cx| {
        t.prepend_history(page("new"), cx);
        t.set_older(true, cx);
    });
    assert_eq!(asked(cx), 0, "it is read from its end");

    let wheel = |cx: &mut VisualTestContext, y: f32| {
        let position = cx.update(|window, _| window.viewport_size());
        cx.simulate_event(ScrollEvent {
            position: point(position.width / 2., position.height / 2.),
            delta: ScrollDelta::Pixels(point(px(0.), px(y))),
            ..Default::default()
        });
    };
    wheel(cx, 200.);
    assert_eq!(asked(cx), 0, "still far from the first entry");
    for _ in 0..40 {
        wheel(cx, 400.);
        draw(cx);
    }
    assert_eq!(asked(cx), 1, "asked once, however long the page takes");

    // The page comes: what was read stays where it is.
    let top = |cx: &mut VisualTestContext| view.read_with(cx, |t, _| t.list_state().logical_scroll_top());
    let before = top(cx);
    view.update(cx, |t, cx| {
        t.prepend_history(page("old"), cx);
        t.set_older(true, cx);
    });
    assert_eq!(asked(cx), 0, "one page is enough for now");
    let after = top(cx);
    assert_eq!(after.item_ix, before.item_ix + 50);
    assert_eq!(after.offset_in_item, before.offset_in_item);

    // Another conversation is read from its end again, and a short one asks
    // at once: there is nothing to scroll.
    view.update(cx, |t, cx| {
        t.clear(cx);
        t.prepend_history(page("other"), cx);
        t.set_older(true, cx);
    });
    assert_eq!(asked(cx), 0);
    view.update(cx, |t, cx| {
        t.clear(cx);
        t.prepend_history(page("short").split_off(48), cx);
        t.set_older(true, cx);
    });
    assert_eq!(asked(cx), 1);
}

#[gpui_kit::test]
fn transcript_folded_tool_calls_are_one_line_each(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new("transcript", cx));
    let calls: Vec<_> = (0..3)
        .map(|i| {
            view.update(cx, |t, cx| {
                let call = t.push_tool_call("grep", "word ".repeat(400), cx);
                t.set_time(call, Some(1_700_000_000), cx).unwrap();
                let output = ToolOutput::inline("a line\n".repeat(if i == 0 { 50 } else { 1 }));
                t.set_tool_output(call, output, ToolStatus::Ok, cx).unwrap();
                call
            })
        })
        .collect();
    draw(cx);
    let mut top = |ix: usize| {
        let header = cx.debug_bounds(sel(format!("transcript-tool-{}", calls[ix].0))).unwrap();
        (header.origin.y, header.size.width)
    };
    let (first, second, third) = (top(0), top(1), top(2));
    assert_eq!(second.0 - first.0, third.0 - second.0, "a long output takes no room while folded");
    assert_eq!(first.1, second.1, "long arguments do not widen the line");
}

#[gpui_kit::test]
fn transcript_tool_call_expands_on_click_and_fetches_chunks_byte_exact(cx: &mut TestAppContext) {
    init(cx);
    let fetched = Rc::new(RefCell::new(Vec::<ChunkRequest>::new()));
    let hook = fetched.clone();
    let (view, cx) = cx.add_window_view(move |_, cx| {
        let hook = hook.clone();
        TranscriptView::new("transcript", cx)
            .markdown(false)
            .on_fetch(move |req, _| hook.borrow_mut().push(req.clone()))
    });
    let events = record::<_, TranscriptEvent>(&view, cx);

    let full: String = "line ✓\n".repeat(80_000); // 640 000 bytes: three chunks
    let size = full.len() as u64;
    let call = view.update(cx, |t, cx| {
        let call = t.push_tool_call("grep", "pattern=foo", cx);
        t.set_tool_output(
            call,
            ToolOutput::offloaded(&full, size, "text/plain", "blake3:f00"),
            ToolStatus::Ok,
            cx,
        )
        .unwrap();
        call
    });
    draw(cx);
    assert!(
        events.borrow().is_empty(),
        "a folded output fetches nothing"
    );

    let header = cx
        .debug_bounds(sel(format!("transcript-tool-{}", call.0)))
        .expect("tool header rendered");
    cx.simulate_click(header.center(), Modifiers::default());
    draw(cx);

    assert_eq!(
        view.read_with(cx, |t, _| t.model().is_folded(call)),
        Some(false)
    );
    let first = match events.borrow().as_slice() {
        [
            TranscriptEvent::FoldChanged {
                entry,
                folded: false,
            },
            TranscriptEvent::FetchChunk(req),
        ] => {
            assert_eq!(*entry, call);
            req.clone()
        }
        other => panic!("unexpected events {other:?}"),
    };
    assert_eq!((first.offset, first.len), (0, CHUNK_BYTES as u64));
    assert_eq!(
        fetched.borrow().as_slice(),
        std::slice::from_ref(&first),
        "the on_fetch hook sees it too"
    );

    // Answer it; then "Load more" asks for the next chunk.
    let bytes = full.as_bytes();
    let mut req = first;
    loop {
        let (o, l) = (req.offset as usize, req.len as usize);
        let done = view
            .update(cx, |t, cx| {
                t.supply_chunk(call, req.offset, &bytes[o..o + l], cx)
            })
            .unwrap();
        draw(cx);
        if done {
            break;
        }
        let more = cx
            .debug_bounds(sel(format!("transcript-load-more-{}", call.0)))
            .expect("load more shown");
        let before = fetched.borrow().len();
        cx.simulate_click(more.center(), Modifiers::default());
        draw(cx);
        assert_eq!(fetched.borrow().len(), before + 1);
        req = fetched.borrow().last().unwrap().clone();
        assert_eq!(req.offset, (o + l) as u64);
    }
    assert!(
        cx.debug_bounds(sel(format!("transcript-load-more-{}", call.0)))
            .is_none(),
        "complete: no load more"
    );
    assert_eq!(fetched.borrow().len(), 3);
    view.read_with(cx, |t, _| {
        let Some(Entry {
            kind: EntryKind::ToolCall {
                output: Some(o), ..
            },
            ..
        }) = t.model().entry(call)
        else {
            unreachable!()
        };
        assert_eq!(o.loaded(), bytes);
    });

    // Folding again via the header; releasing frees the bytes.
    view.update(cx, |t, _| {
        t.list_state().scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.),
        })
    });
    draw(cx);
    let header = cx
        .debug_bounds(sel(format!("transcript-tool-{}", call.0)))
        .unwrap();
    cx.simulate_click(header.center(), Modifiers::default());
    draw(cx);
    assert_eq!(
        view.read_with(cx, |t, _| t.model().is_folded(call)),
        Some(true)
    );
    assert_eq!(
        view.update(cx, |t, cx| t.release_chunks(call, cx)),
        Ok(bytes.len())
    );
}

#[gpui_kit::test]
fn transcript_deferred_on_fetch_can_supply_chunk_synchronously_and_empty_chunk_stops_loop(
    cx: &mut TestAppContext,
) {
    init(cx);
    let view_slot: Rc<RefCell<Option<Entity<TranscriptView>>>> = Rc::new(RefCell::new(None));
    let fetch_count = Rc::new(RefCell::new(0usize));
    let return_empty = Rc::new(RefCell::new(false));
    let payload = Rc::new("row\n".repeat(4)); // 16 bytes, <= AUTOLOAD_LINES

    let slot_hook = view_slot.clone();
    let count_hook = fetch_count.clone();
    let empty_hook = return_empty.clone();
    let payload_hook = payload.clone();
    let (view, cx) = cx.add_window_view(move |_, cx| {
        let slot = slot_hook.clone();
        let count = count_hook.clone();
        let empty = empty_hook.clone();
        let data = payload_hook.clone();
        TranscriptView::new("transcript", cx)
            .markdown(false)
            .on_fetch(move |req, cx| {
                *count.borrow_mut() += 1;
                if let Some(view) = slot.borrow().clone() {
                    let bytes: &[u8] = if *empty.borrow() {
                        &[]
                    } else {
                        let start = req.offset as usize;
                        let end = (start + req.len as usize).min(data.len());
                        &data.as_bytes()[start..end]
                    };
                    // Must not panic with a double-borrow of TranscriptView.
                    view.update(cx, |t, cx| {
                        let _ = t.supply_chunk(req.entry, req.offset, bytes, cx);
                    });
                }
            })
    });
    *view_slot.borrow_mut() = Some(view.clone());

    let call = view.update(cx, |t, cx| {
        let call = t.push_tool_call("cat", "small.txt", cx);
        t.set_tool_output(
            call,
            ToolOutput::offloaded("row\n", payload.len() as u64, "text/plain", "blake3:sync"),
            ToolStatus::Ok,
            cx,
        )
        .unwrap();
        call
    });
    draw(cx);
    let header = cx
        .debug_bounds(sel(format!("transcript-tool-{}", call.0)))
        .expect("tool header rendered");
    cx.simulate_click(header.center(), Modifiers::default());
    draw(cx);
    draw(cx);

    assert_eq!(*fetch_count.borrow(), 1);
    view.read_with(cx, |t, _| {
        let Some(Entry {
            kind: EntryKind::ToolCall {
                output: Some(o), ..
            },
            ..
        }) = t.model().entry(call)
        else {
            unreachable!()
        };
        assert_eq!(o.loaded(), payload.as_bytes());
    });

    // Empty chunk on an incomplete output pauses autoload (no infinite loop).
    *return_empty.borrow_mut() = true;
    *fetch_count.borrow_mut() = 0;
    let call2 = view.update(cx, |t, cx| {
        let c = t.push_tool_call("cat", "broken.txt", cx);
        t.set_tool_output(
            c,
            ToolOutput::offloaded("row\n", 100, "text/plain", "blake3:empty"),
            ToolStatus::Ok,
            cx,
        )
        .unwrap();
        c
    });
    draw(cx);
    let header2 = cx
        .debug_bounds(sel(format!("transcript-tool-{}", call2.0)))
        .expect("tool2 header rendered");
    cx.simulate_click(header2.center(), Modifiers::default());
    draw(cx);
    draw(cx);
    draw(cx);
    assert_eq!(
        *fetch_count.borrow(),
        1,
        "empty chunk must pause autoload instead of looping on render"
    );
    view.read_with(cx, |t, _| {
        let Some(Entry {
            kind: EntryKind::ToolCall {
                output: Some(o), ..
            },
            ..
        }) = t.model().entry(call2)
        else {
            unreachable!()
        };
        assert!(o.is_autoload_paused());
    });
}

#[gpui_kit::test]
fn transcript_set_folded_invokes_on_fetch_and_scroll_autoloads(cx: &mut TestAppContext) {
    init(cx);
    let fetched = Rc::new(RefCell::new(Vec::<ChunkRequest>::new()));
    let hook = fetched.clone();
    let (view, cx) = cx.add_window_view(move |_, cx| {
        let hook = hook.clone();
        TranscriptView::new("transcript", cx)
            .markdown(false)
            .on_fetch(move |req, _| hook.borrow_mut().push(req.clone()))
    });
    let events = record::<_, TranscriptEvent>(&view, cx);

    // Build a ~260 KiB output with short lines so chunk 0 (256 KiB) has many
    // lines (far exceeding AUTOLOAD_LINES), then verify scrolling triggers chunk 1.
    let line = "abcdefghi\n"; // 10 bytes
    let full = line.repeat(26_500); // 265,000 bytes (2 chunks)
    let call = view.update(cx, |t, cx| {
        let call = t.push_tool_call("cat", "two_chunks.txt", cx);
        t.set_tool_output(
            call,
            ToolOutput::offloaded(&full, full.len() as u64, "text/plain", "blake3:auto"),
            ToolStatus::Ok,
            cx,
        )
        .unwrap();
        call
    });
    draw(cx);

    // Programmatic set_folded(false) must invoke on_fetch too (M2).
    view.update(cx, |t, cx| t.set_folded(call, false, cx).unwrap());
    draw(cx);
    assert_eq!(fetched.borrow().len(), 1);
    assert_eq!(fetched.borrow()[0].offset, 0);
    assert!(
        events
            .borrow()
            .iter()
            .any(|e| matches!(e, TranscriptEvent::FetchChunk(r) if r.offset == 0))
    );

    // Supply chunk 0 (not near end at scroll top).
    let bytes = full.as_bytes();
    view.update(cx, |t, cx| {
        t.supply_chunk(call, 0, &bytes[..CHUNK_BYTES], cx).unwrap();
    });
    draw(cx);
    assert_eq!(
        fetched.borrow().len(),
        1,
        "top of chunk 0 does not autoload"
    );

    // Verify rendering output lines near the end schedules chunk 1 without clicking Load more.
    // Note: in headless smoke tests we drive the autoload threshold by supplying almost all
    // lines except a tail chunk small enough to fit inside AUTOLOAD_LINES after expanding.
    let small_full = "line\n".repeat(40); // 200 bytes, 40 lines <= AUTOLOAD_LINES
    let call2 = view.update(cx, |t, cx| {
        let c = t.push_tool_call("cat", "near_end.txt", cx);
        t.set_tool_output(
            c,
            ToolOutput::offloaded(
                &small_full,
                small_full.len() as u64,
                "text/plain",
                "blake3:near",
            ),
            ToolStatus::Ok,
            cx,
        )
        .unwrap();
        t.set_folded(c, false, cx).unwrap();
        c
    });
    draw(cx);
    view.update(cx, |t, cx| {
        // Supply half the output; remaining bytes are visible within AUTOLOAD_LINES.
        t.supply_chunk(call2, 0, &small_full.as_bytes()[..100], cx)
            .unwrap();
    });
    draw(cx);
    assert!(
        fetched
            .borrow()
            .iter()
            .any(|r| r.entry == call2 && r.offset == 100),
        "scroll-visible near-end output should autoload next chunk: {:?}",
        *fetched.borrow()
    );
}

#[cfg(feature = "markdown")]
#[gpui_kit::test]
fn transcript_markdown_state_tracks_the_message_text(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) = cx.add_window_view(|_, cx| TranscriptView::new("transcript", cx));
    let id = view.update(cx, |t, cx| {
        let id = t.push_message(Role::Assistant, "# Title\n\n", cx);
        t.append_delta(id, "Hello ", cx).unwrap();
        t.append_delta(id, "**world**\n", cx).unwrap();
        id
    });
    draw(cx);

    let mut expected = String::from("# Title\n\nHello **world**\n");
    for frame in 0..50 {
        let chunk: Vec<String> = (0..200).map(|k| format!("δ{} ", frame * 200 + k)).collect();
        for d in &chunk {
            expected.push_str(d);
        }
        view.update(cx, |t, cx| {
            for d in &chunk {
                t.append_delta(id, d, cx).unwrap();
            }
        });
        if frame % 10 == 9 {
            draw(cx);
        }
    }
    view.update(cx, |t, cx| t.finish(id, cx)).unwrap();
    draw(cx);
    view.read_with(cx, |t, _| {
        assert!(t.is_markdown());
        let md = t.rendered.get(&id).expect("a ChatMarkdown per message");
        assert_eq!(md.message().source_text(), expected);
    });
}

// ---------------------------------------------------------------------------
// Composer
// ---------------------------------------------------------------------------

#[gpui_kit::test]
fn composer_submits_on_enter_walks_history_and_removes_chips(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) = cx.add_window_view(|window, cx| {
        PromptComposer::new("composer", window, cx).modes(["Ask", "Act"])
    });
    let events = record::<_, ComposerEvent>(&view, cx);
    draw(cx);

    // Type and press Enter.
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    cx.simulate_input("first prompt");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(
        view.read_with(cx, |c, cx| c.text(cx)),
        "",
        "the field clears on submit"
    );
    match events.borrow().as_slice() {
        [ComposerEvent::Submit(s)] => {
            assert_eq!((s.text.as_str(), s.mode), ("first prompt", Some(0)))
        }
        other => panic!("unexpected events {other:?}"),
    }

    // Shift+Enter breaks the line instead.
    cx.simulate_input("a");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("b");
    draw(cx);
    assert_eq!(view.read_with(cx, |c, cx| c.text(cx)), "a\nb");
    assert_eq!(events.borrow().len(), 1);

    // Up on the first line recalls the history; Down returns the draft.
    view.update_in(cx, |c, window, cx| c.set_text("draft", window, cx));
    cx.simulate_keystrokes("up");
    draw(cx);
    assert_eq!(view.read_with(cx, |c, cx| c.text(cx)), "first prompt");
    assert_eq!(
        view.read_with(cx, |c, cx| c.editor().read(cx).cursor_position().character),
        "first prompt".encode_utf16().count() as u32,
        "recalled single-line history puts caret at end"
    );
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(view.read_with(cx, |c, cx| c.text(cx)), "draft");

    // Attachment chips remove on click.
    view.update(cx, |c, cx| {
        c.add_attachment(Attachment::new("f1", "notes.md").detail("2 KiB"), cx);
        c.add_attachment(Attachment::new("f2", "log.txt"), cx);
    });
    draw(cx);
    let remove = cx
        .debug_bounds("composer-remove-f1")
        .expect("chip remove button");
    cx.simulate_click(remove.center(), Modifiers::default());
    draw(cx);
    view.read_with(cx, |c, _| {
        assert_eq!(
            c.model()
                .attachments()
                .iter()
                .map(|a| a.id.as_ref())
                .collect::<Vec<_>>(),
            vec!["f2"]
        );
    });
    assert!(
        matches!(events.borrow().last(), Some(ComposerEvent::AttachmentRemoved(a)) if a.id.as_ref() == "f1")
    );
}

/// A composer in a panel of a given height.
struct ComposerPane {
    composer: Entity<PromptComposer>,
    height: f32,
}

impl Render for ComposerPane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(400.))
            .h(px(self.height))
            .flex()
            .flex_col()
            .child(self.composer.clone())
            .child(div().debug_selector(|| "under".into()).h(px(20.)).flex_none())
    }
}

#[gpui_kit::test]
fn a_filling_composer_gives_its_text_box_the_height_that_is_left(cx: &mut TestAppContext) {
    init(cx);
    let (pane, cx) = cx.add_window_view(|window, cx| ComposerPane {
        composer: cx.new(|cx| PromptComposer::new("composer", window, cx).fill()),
        height: 400.,
    });
    draw(cx);
    let box_height =
        |cx: &mut VisualTestContext| f32::from(cx.debug_bounds("composer-text").unwrap().size.height);
    let tall = box_height(cx);
    assert!(tall > 300., "{tall}");
    let under = cx.debug_bounds("under").unwrap();
    assert_eq!(under.bottom(), px(400.), "what stands below it stays at the bottom");
    pane.update(cx, |p, cx| {
        p.height = 40.;
        cx.notify();
    });
    draw(cx);
    let short = box_height(cx);
    assert!((40. ..100.).contains(&short), "two rows remain: {short}");
}

#[gpui_kit::test]
fn composer_ctrl_enter_mode_and_stop_while_running(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) = cx.add_window_view(|window, cx| {
        PromptComposer::new("composer", window, cx).submit_key(SubmitKey::CtrlEnter, cx)
    });
    let events = record::<_, ComposerEvent>(&view, cx);
    draw(cx);
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    cx.simulate_input("x");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("y");
    draw(cx);
    assert_eq!(
        view.read_with(cx, |c, cx| c.text(cx)),
        "x\ny",
        "Enter breaks the line"
    );
    assert!(events.borrow().is_empty());
    cx.simulate_keystrokes("ctrl-enter");
    draw(cx);
    assert!(matches!(events.borrow().as_slice(), [ComposerEvent::Submit(s)] if s.text == "x\ny"));

    // Running: Send becomes Stop; Enter is refused; Stop and Escape cancel.
    view.update(cx, |c, cx| c.set_running(true, cx));
    draw(cx);
    assert!(cx.debug_bounds("composer-send").is_none());
    let stop = cx
        .debug_bounds("composer-stop")
        .expect("stop button while running");
    cx.simulate_input("z");
    cx.simulate_keystrokes("ctrl-enter");
    draw(cx);
    assert_eq!(events.borrow().len(), 1, "no submit while running");
    cx.simulate_click(stop.center(), Modifiers::default());
    draw(cx);
    assert_eq!(events.borrow().last(), Some(&ComposerEvent::Cancel));
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(
        events
            .borrow()
            .iter()
            .filter(|e| **e == ComposerEvent::Cancel)
            .count(),
        2
    );
}

#[gpui_kit::test]
fn composer_allow_submit_while_running_keeps_send_modes_and_escape(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) = cx.add_window_view(|window, cx| {
        PromptComposer::new("composer", window, cx)
            .modes(["Queue", "Steer", "Interrupt"])
            .allow_submit_while_running(true, cx)
    });
    let events = record::<_, ComposerEvent>(&view, cx);
    view.update(cx, |c, cx| c.set_running(true, cx));
    draw(cx);

    assert!(cx.debug_bounds("composer-stop").is_some(), "stop shown");
    assert!(
        cx.debug_bounds("composer-send").is_some(),
        "send stays shown alongside stop"
    );

    view.update(cx, |c, cx| c.set_mode(1, cx));
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    cx.simulate_input("steer now");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(view.read_with(cx, |c, cx| c.text(cx)), "");
    assert!(matches!(
        events.borrow().as_slice(),
        [
            ComposerEvent::ModeChanged(1),
            ComposerEvent::Submit(s),
        ] if s.text == "steer now" && s.mode == Some(1)
    ));

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(events.borrow().last(), Some(&ComposerEvent::Cancel));

    // When mid-run submit is disabled with SubmitKey::Enter, plain Enter
    // inserts a newline instead of silently vanishing.
    view.update(cx, |c, cx| c.set_allow_submit_while_running(false, cx));
    draw(cx);
    assert!(cx.debug_bounds("composer-send").is_none());
    cx.update(|window, cx| {
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    cx.simulate_input("a");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("b");
    draw(cx);
    assert_eq!(
        view.read_with(cx, |c, cx| c.text(cx)),
        "a\nb",
        "Enter inserts newline when mid-run submit is blocked"
    );

    // Restore recovers failed submission text, mode, and attachments (M7).
    let saved = Submission {
        text: "retry me".into(),
        mode: Some(2),
        attachments: vec![Attachment::new("r1", "patch.diff")],
    };
    view.update_in(cx, |c, window, cx| c.restore(saved, window, cx));
    draw(cx);
    view.read_with(cx, |c, cx| {
        assert_eq!(c.text(cx), "retry me");
        assert_eq!(c.model().mode(), Some(2));
        assert_eq!(c.model().attachments().len(), 1);
    });
}

// ---------------------------------------------------------------------------
// Decision card
// ---------------------------------------------------------------------------

struct CardRoot {
    resolved: Option<Decision>,
    decisions: Rc<RefCell<Vec<Decision>>>,
}

impl Render for CardRoot {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let log = self.decisions.clone();
        let this = cx.entity().downgrade();
        let request = DecisionRequest::new("Apply patch to src/lib.rs?")
            .summary("Fixes the off-by-one in the chunk planner.")
            .kind("write")
            .preview(DecisionPreview::Diff(
                "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-old\n+new\n".into(),
            ));
        div().size_full().p_4().child(
            DecisionCard::new("decision", request)
                .resolved(self.resolved)
                .on_decide(move |d, _, cx| {
                    log.borrow_mut().push(d);
                    if let Some(e) = this.upgrade() {
                        e.update(cx, |r, cx| {
                            r.resolved = Some(d);
                            cx.notify();
                        });
                    }
                }),
        )
    }
}

#[gpui_kit::test]
fn decision_card_buttons_and_keys_emit_decisions(cx: &mut TestAppContext) {
    init(cx);
    let log = Rc::new(RefCell::new(Vec::new()));
    let decisions = log.clone();
    let (root, cx) = cx.add_window_view(move |_, _| CardRoot {
        resolved: None,
        decisions,
    });
    draw(cx);
    for sel in ["decision-allow", "decision-deny", "decision-always"] {
        assert!(cx.debug_bounds(sel).is_some(), "{sel} rendered");
    }

    let always = cx.debug_bounds("decision-always").unwrap();
    cx.simulate_click(always.center(), Modifiers::default());
    draw(cx);
    assert_eq!(log.borrow().as_slice(), &[Decision::Always]);
    assert!(
        cx.debug_bounds("decision-allow").is_none(),
        "resolved: the actions give way to the outcome"
    );

    // Back to pending; a click on the card's title focuses it, and `n` denies.
    root.update(cx, |r, cx| {
        r.resolved = None;
        cx.notify();
    });
    draw(cx);
    let title = cx.debug_bounds("decision-title").expect("title rendered");
    cx.simulate_click(title.center(), Modifiers::default());
    draw(cx);
    assert!(
        cx.update(|window, cx| window.focused(cx).is_some()),
        "the card takes focus"
    );
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(log.borrow().len(), 1, "Enter never decides");
    cx.simulate_keystrokes("shift-y");
    cx.simulate_keystrokes("shift-n");
    cx.simulate_keystrokes("shift-a");
    draw(cx);
    assert_eq!(log.borrow().len(), 1, "Shift+Y/N/A never decide");
    cx.simulate_keystrokes("n");
    draw(cx);
    assert_eq!(log.borrow().as_slice(), &[Decision::Always, Decision::Deny]);
}

#[gpui_kit::test]
fn decision_card_long_preview_is_scrollable(cx: &mut TestAppContext) {
    init(cx);
    struct LongPreviewRoot;
    impl Render for LongPreviewRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let diff: String = (0..60).map(|i| format!("+line {i}\n")).collect();
            let req =
                DecisionRequest::new("Apply large patch?").preview(DecisionPreview::Diff(diff));
            div()
                .size_full()
                .p_4()
                .child(DecisionCard::new("long", req))
        }
    }
    let (_, cx) = cx.add_window_view(|_, _| LongPreviewRoot);
    draw(cx);
    let bounds = cx
        .debug_bounds("decision-preview")
        .expect("scrollable preview rendered");
    // Preview container must remain capped near PREVIEW_MAX_H (220 px + 12 px padding).
    assert!(
        f32::from(bounds.size.height) <= 236.0,
        "preview height should stay capped, got {:?}",
        bounds.size.height
    );
    assert!(
        f32::from(bounds.size.height) > 100.0,
        "preview should be visible"
    );
}

//! A scrolling container with LaceStyle scrollbars laid over its edges.
//!
//! [`ScrollArea`] wraps a `Div` (style it and add children as usual), owns a
//! `ScrollHandle` in keyed state and overlays a [`Scrollbar`] per enabled
//! axis. Wheel scrolling stays with GPUI's overflow handling; the bars read
//! the handle's offset each frame and write it back when dragged.

use gpui_kit::gpui::{
    canvas, div, point, prelude::FluentBuilder, px, AnyElement, App, Div, ElementId, InteractiveElement,
    IntoElement, ParentElement, Pixels, RenderOnce, ScrollHandle, StatefulInteractiveElement, StyleRefinement,
    Styled, Window,
};

use super::chrome::Scrollbar;
use super::interaction::child_id;
use crate::style::ActiveStyle;

/// When a [`ScrollArea`] shows its scrollbars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarVisibility {
    /// Whenever the content overflows on that axis.
    #[default]
    Always,
    /// Only while the pointer is over the area (or a bar is dragged).
    Hover,
    /// Only while scrolling, fading out [`SCROLLING_LINGER_MS`] after the
    /// last movement (or while the pointer is on the bar).
    Scrolling,
    /// Never: the area still scrolls with the wheel.
    Never,
}

/// How long a [`ScrollbarVisibility::Scrolling`] bar stays after the last
/// scroll movement before it starts to fade, ms.
pub const SCROLLING_LINGER_MS: u64 = 2000;
/// How long a bar that comes and goes takes to fade in, ms.
pub const BAR_FADE_IN_MS: f32 = 300.0;
/// How long it takes to fade out, ms.
pub const BAR_FADE_OUT_MS: f32 = 500.0;

/// The opacity of bars that come and go: eases toward shown or hidden.
#[derive(Clone, Copy, Default)]
pub(crate) struct BarFade {
    opacity: f32,
    from: f32,
    want: bool,
    start: Option<std::time::Instant>,
}

impl BarFade {
    /// Move toward `want`; the opacity now and whether it is still moving.
    pub(crate) fn step(&mut self, want: bool) -> (f32, bool) {
        let target = if want { 1.0 } else { 0.0 };
        if want != self.want {
            self.want = want;
            self.from = self.opacity;
            self.start = (self.opacity != target).then(std::time::Instant::now);
        }
        if let Some(t0) = self.start {
            let ms = if want { BAR_FADE_IN_MS } else { BAR_FADE_OUT_MS };
            let k = (t0.elapsed().as_secs_f32() * 1000.0 / ms).min(1.0);
            let e = 1.0 - (1.0 - k).powi(3);
            self.opacity = self.from + (target - self.from) * e;
            if k >= 1.0 {
                self.start = None;
            }
        }
        (self.opacity, self.start.is_some())
    }
}

#[derive(Clone, Copy, Default)]
struct AreaUi {
    hovered: bool,
    on_bar: bool,
    last_offset: (f32, f32),
    last_move: Option<std::time::Instant>,
    fade: BarFade,
}

/// A scroll container with overlaid LaceStyle scrollbars.
#[derive(IntoElement)]
pub struct ScrollArea {
    id: ElementId,
    content: Div,
    vertical: bool,
    horizontal: bool,
    visibility: ScrollbarVisibility,
    lane_on_overflow: bool,
}

impl ScrollArea {
    /// A vertically scrolling area.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), content: div(), vertical: true, horizontal: false, visibility: ScrollbarVisibility::Always, lane_on_overflow: false }
    }

    /// Wrap an already styled `Div`.
    pub fn with(id: impl Into<ElementId>, content: Div) -> Self {
        Self { content, ..Self::new(id) }
    }

    /// Scroll vertically (on by default).
    pub fn vertical(mut self, on: bool) -> Self {
        self.vertical = on;
        self
    }

    /// Scroll horizontally (off by default).
    pub fn horizontal(mut self, on: bool) -> Self {
        self.horizontal = on;
        self
    }

    /// Keep room for the vertical bar only while the content does not fit,
    /// so content that fits has the full width.
    pub fn lane_on_overflow(mut self) -> Self {
        self.lane_on_overflow = true;
        self
    }

    /// When the bars show.
    pub fn scrollbars(mut self, visibility: ScrollbarVisibility) -> Self {
        self.visibility = visibility;
        self
    }
}

impl Styled for ScrollArea {
    fn style(&mut self) -> &mut StyleRefinement {
        self.content.style()
    }
}

impl ParentElement for ScrollArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.content.extend(elements);
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window.use_keyed_state(child_id(&self.id, "handle"), cx, |_, _| ScrollHandle::new());
        let ui = window.use_keyed_state(child_id(&self.id, "area"), cx, |_, _| AreaUi::default());
        let handle = handle.read(cx).clone();
        let style = cx.lace().clone();
        let extent = style.scrollbar_width;

        let (vertical, horizontal) = (self.vertical, self.horizontal);
        let offset = handle.offset();
        let max = handle.max_offset();
        let view = handle.bounds().size;
        let show = match self.visibility {
            ScrollbarVisibility::Always => true,
            ScrollbarVisibility::Hover => ui.read(cx).hovered,
            ScrollbarVisibility::Scrolling => {
                let now = std::time::Instant::now();
                let cur = (f32::from(offset.x), f32::from(offset.y));
                let u = *ui.read(cx);
                let moved = u.last_offset != cur;
                if moved {
                    ui.update(cx, |u, _| {
                        u.last_offset = cur;
                        u.last_move = Some(now);
                    });
                }
                let recent = moved
                    || u.last_move.is_some_and(|t| now.duration_since(t).as_millis() < u128::from(SCROLLING_LINGER_MS));
                if moved {
                    // Re-render once the linger time is up so the bar hides.
                    let entity = window.current_view();
                    let delay = std::time::Duration::from_millis(SCROLLING_LINGER_MS + 20);
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(delay).await;
                        cx.update(|cx| cx.notify(entity));
                    })
                    .detach();
                }
                recent || u.on_bar
            }
            ScrollbarVisibility::Never => false,
        };
        let opacity = if self.visibility == ScrollbarVisibility::Always {
            1.0
        } else {
            let (op, running) = ui.update(cx, |u, _| u.fade.step(show));
            if running {
                window.request_animation_frame();
            }
            op
        };
        let show_v = opacity > 0.0 && vertical && f32::from(max.y) > 0.5;
        let show_h = opacity > 0.0 && horizontal && f32::from(max.x) > 0.5;

        // Keep the content clear of the vertical bar's lane (whether or not
        // it is showing right now, so nothing reflows when it appears).
        // Bars that come and go (hover / scrolling) overlay the content.
        let reserve = vertical
            && self.visibility == ScrollbarVisibility::Always
            && (!self.lane_on_overflow || f32::from(max.y) > 0.5);
        let mut content = self
            .content
            .when(reserve, |d| d.pr(px(extent)))
            .id(child_id(&self.id, "content"))
            .size_full()
            .track_scroll(&handle);
        content = match (vertical, horizontal) {
            (true, true) => content.overflow_scroll(),
            (true, false) => content.overflow_y_scroll(),
            (false, true) => content.overflow_x_scroll(),
            (false, false) => content,
        };

        let vbar = show_v.then(|| {
            let h = handle.clone();
            div()
                .id(child_id(&self.id, "vlane"))
                .on_hover({
                    let ui = ui.clone();
                    move |over, window, cx| {
                        ui.update(cx, |u, _| u.on_bar = *over);
                        window.refresh();
                    }
                })
                .absolute()
                .top_0()
                .right_0()
                .bottom(px(if show_h { extent } else { 0.0 }))
                .w(px(extent))
                .opacity(opacity)
                .child(
                    Scrollbar::new(
                        child_id(&self.id, "vbar"),
                        f64::from(-f32::from(offset.y)),
                        f64::from(f32::from(max.y)),
                        f64::from(f32::from(view.height)),
                    )
                    .vertical()
                    .on_scroll(move |v, window, _| {
                        h.set_offset(point(h.offset().x, px(-(v as f32))));
                        window.refresh();
                    }),
                )
        });
        let hbar = show_h.then(|| {
            let h = handle.clone();
            div()
                .id(child_id(&self.id, "hlane"))
                .on_hover({
                    let ui = ui.clone();
                    move |over, window, cx| {
                        ui.update(cx, |u, _| u.on_bar = *over);
                        window.refresh();
                    }
                })
                .absolute()
                .left_0()
                .bottom_0()
                .right(px(if show_v { extent } else { 0.0 }))
                .h(px(extent))
                .opacity(opacity)
                .child(
                    Scrollbar::new(
                        child_id(&self.id, "hbar"),
                        f64::from(-f32::from(offset.x)),
                        f64::from(f32::from(max.x)),
                        f64::from(f32::from(view.width)),
                    )
                    .on_scroll(move |v, window, _| {
                        h.set_offset(point(px(-(v as f32)), h.offset().y));
                        window.refresh();
                    }),
                )
        });

        // The bars are made from what the frame before measured. When this
        // one measures something else, the next one shows it.
        let owner = window.current_view();
        let measured = canvas(
            move |_, window, _| {
                let differs = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() > 0.5;
                let (now, size) = (handle.max_offset(), handle.bounds().size);
                if differs(now.x, max.x)
                    || differs(now.y, max.y)
                    || differs(size.width, view.width)
                    || differs(size.height, view.height)
                {
                    window.on_next_frame(move |_, cx| cx.notify(owner));
                }
            },
            |_, _, _, _| {},
        );

        let hover_state = ui.clone();
        div()
            .id(self.id.clone())
            .relative()
            .size_full()
            .overflow_hidden()
            .when(self.visibility == ScrollbarVisibility::Hover, |d| {
                d.on_hover(move |over, window, cx| {
                    hover_state.update(cx, |u, _| u.hovered = *over);
                    window.refresh();
                })
            })
            .child(content)
            .child(measured.absolute().size_0())
            .children(vbar)
            .children(hbar)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gpui_kit::gpui::{Context, Entity, Hsla, Modifiers, Render, black, white};
    use gpui_kit::{TestAppContext, VisualTestContext};

    use super::*;

    fn init(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            assert!(crate::style::install_preset("dracula", cx));
        });
    }

    /// Draw as the screen does: a frame now, and the ones it asks for.
    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
    }

    struct Pane {
        height: f32,
    }

    impl Render for Pane {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(200.)).h(px(self.height)).child(
                ScrollArea::new("area").lane_on_overflow().flex().flex_col().child(
                    div().debug_selector(|| "inner".into()).w_full().h(px(100.)).flex_none(),
                ),
            )
        }
    }

    #[gpui_kit::test]
    fn the_bar_takes_room_only_while_the_content_does_not_fit(cx: &mut TestAppContext) {
        init(cx);
        let (pane, cx): (Entity<Pane>, _) = cx.add_window_view(|_, _| Pane { height: 150. });
        draw(cx);
        let width = |cx: &mut VisualTestContext| f32::from(cx.debug_bounds("inner").unwrap().size.width);
        assert_eq!(width(cx), 200.);
        for (height, full) in [(50., false), (150., true)] {
            pane.update(cx, |p, cx| {
                p.height = height;
                cx.notify();
            });
            draw(cx);
            assert_eq!(width(cx) == 200., full, "at {height}: {}", width(cx));
        }
    }

    /// What an icon is: a child that takes its colour from around it.
    #[derive(IntoElement)]
    struct Ink(Rc<RefCell<Hsla>>);

    impl RenderOnce for Ink {
        fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
            *self.0.borrow_mut() = window.text_style().color;
            div().size(px(10.))
        }
    }

    struct Mover {
        down: Rc<Cell<bool>>,
        ink: Rc<RefCell<Hsla>>,
    }

    impl Render for Mover {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let down = self.down.clone();
            let owner = cx.entity_id();
            div().size_full().child(
                div()
                    .id("mover")
                    .absolute()
                    .left_0()
                    .top(px(if down.get() { 100. } else { 0. }))
                    .size(px(20.))
                    .text_color(black())
                    .hover(|d| d.text_color(white()))
                    .on_click(move |_, _, cx| {
                        down.set(true);
                        cx.notify(owner);
                    })
                    .child(Ink(self.ink.clone())),
            )
        }
    }

    #[gpui_kit::test]
    fn a_button_that_moves_away_when_pressed_leaves_its_hover_colour(cx: &mut TestAppContext) {
        init(cx);
        let ink = Rc::new(RefCell::new(Hsla::default()));
        let (_view, cx) =
            cx.add_window_view(|_, _| Mover { down: Rc::default(), ink: ink.clone() });
        cx.simulate_mouse_move(point(px(300.), px(300.)), None, Modifiers::default());
        draw(cx);
        assert_eq!(*ink.borrow(), black());
        let at = point(px(10.), px(10.));
        cx.simulate_mouse_move(at, None, Modifiers::default());
        draw(cx);
        assert_eq!(*ink.borrow(), white(), "under the pointer");
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
        assert_eq!(*ink.borrow(), black(), "the pointer never moved");
    }
}

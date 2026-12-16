//! Minimal backend probe: a ticking counter and a click counter, with no
//! Lace code. If the tick stops advancing, the GPUI backend is not driving
//! frames.
//!
//! cargo run --example fast_probe --features gpui-fast

use std::time::Duration;

use gpui_kit::gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, Context, MouseButton, Window, WindowBounds,
    WindowOptions,
};

struct Probe {
    ticks: u32,
    clicks: u32,
}

impl Probe {
    fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            if this.update(cx, |this, cx| {
                this.ticks += 1;
                cx.notify();
            })
            .is_err()
            {
                break;
            }
        })
        .detach();
        Self { ticks: 0, clicks: 0 }
    }
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_8()
            .bg(rgb(0x202030))
            .text_color(rgb(0xffffff))
            .text_size(px(28.))
            .child(format!("ticks: {}", self.ticks))
            .child(
                div()
                    .id("probe-button")
                    .p_4()
                    .bg(rgb(0x5050a0))
                    .hover(|s| s.bg(rgb(0x8080e0)))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.clicks += 1;
                        cx.notify();
                    }))
                    .child(format!("clicks: {}", self.clicks)),
            )
    }
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(500.), px(300.)), cx);
        cx.open_window(
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
            |_, cx| cx.new(Probe::new),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

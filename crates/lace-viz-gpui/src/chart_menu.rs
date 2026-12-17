//! A small theme-styled context menu shared by the 2D chart views.
//!
//! `lace-viz-gpui` sits below `lace-widgets` in the dependency graph, so the
//! chart views cannot use the Lace `Menu` control directly; this popup paints
//! the same kind of flat panel from the active gpui-kit theme colours.

use std::rc::Rc;

use gpui_kit::component::theme::Theme;
use gpui_kit::gpui::{
    anchored, deferred, div, prelude::FluentBuilder, px, AnyElement, App, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Point, SharedString,
    StatefulInteractiveElement, Styled, Window,
};
use gpui_kit::Hsla;

/// Colours used by the chart context menu.
#[derive(Clone)]
pub(crate) struct ChartMenuStyle {
    pub background: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub hover: Hsla,
}

impl ChartMenuStyle {
    pub(crate) fn from_theme(theme: &Theme) -> Self {
        let colors = &theme.colors;
        Self {
            background: colors.popover,
            border: colors.border,
            text: colors.popover_foreground,
            muted: colors.muted_foreground,
            hover: colors.list_hover,
        }
    }
}

/// An action chosen from the chart context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChartMenuAction {
    ResetView,
    ZoomIn,
    ZoomOut,
    ZoomToFit,
    ResetXAxis,
    ResetYAxis,
    ToggleTooltips,
    ToggleCrosshair,
    CopyValuesAtCursor,
}

/// One row of the context menu.
#[derive(Clone, Debug)]
pub(crate) enum ChartMenuRow {
    Item {
        label: &'static str,
        action: ChartMenuAction,
        checked: Option<bool>,
        enabled: bool,
    },
    Separator,
}

impl ChartMenuRow {
    fn item(
        label: &'static str,
        action: ChartMenuAction,
        checked: Option<bool>,
        enabled: bool,
    ) -> Self {
        Self::Item {
            label,
            action,
            checked,
            enabled,
        }
    }
}

/// Builds the rows of the chart context menu.
pub(crate) fn chart_menu_rows(
    show_tooltip: bool,
    show_crosshair: bool,
    can_copy: bool,
) -> Vec<ChartMenuRow> {
    vec![
        ChartMenuRow::item("Reset view", ChartMenuAction::ResetView, None, true),
        ChartMenuRow::item("Zoom in", ChartMenuAction::ZoomIn, None, true),
        ChartMenuRow::item("Zoom out", ChartMenuAction::ZoomOut, None, true),
        ChartMenuRow::item("Zoom to fit data", ChartMenuAction::ZoomToFit, None, true),
        ChartMenuRow::Separator,
        ChartMenuRow::item("Reset X axis", ChartMenuAction::ResetXAxis, None, true),
        ChartMenuRow::item("Reset Y axis", ChartMenuAction::ResetYAxis, None, true),
        ChartMenuRow::Separator,
        ChartMenuRow::item(
            "Show tooltips",
            ChartMenuAction::ToggleTooltips,
            Some(show_tooltip),
            true,
        ),
        ChartMenuRow::item(
            "Show crosshair",
            ChartMenuAction::ToggleCrosshair,
            Some(show_crosshair),
            true,
        ),
        ChartMenuRow::Separator,
        ChartMenuRow::item(
            "Copy values at cursor",
            ChartMenuAction::CopyValuesAtCursor,
            None,
            can_copy,
        ),
    ]
}

type ActionHandler = Rc<dyn Fn(ChartMenuAction, &mut Window, &mut App)>;
type DismissHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Renders the popup menu at window position `position` (top-left corner).
pub(crate) fn chart_context_menu<A, D>(
    style: &ChartMenuStyle,
    position: Point<Pixels>,
    rows: Vec<ChartMenuRow>,
    on_action: A,
    on_dismiss: D,
) -> AnyElement
where
    A: Fn(ChartMenuAction, &mut Window, &mut App) + 'static,
    D: Fn(&mut Window, &mut App) + 'static,
{
    let on_action: ActionHandler = Rc::new(on_action);
    let on_dismiss: DismissHandler = Rc::new(on_dismiss);
    let background = style.background;
    let border = style.border;
    let text = style.text;
    let muted = style.muted;
    let hover = style.hover;

    let mut panel = div()
        .occlude()
        .min_w(px(184.0))
        .py(px(4.0))
        .flex()
        .flex_col()
        .bg(background)
        .border_1()
        .border_color(border)
        .rounded(px(5.0))
        .text_size(px(11.0))
        .text_color(text)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(move |_, window, cx| on_dismiss(window, cx));

    for (index, row) in rows.into_iter().enumerate() {
        match row {
            ChartMenuRow::Separator => {
                panel = panel.child(
                    div()
                        .h(px(1.0))
                        .mx(px(4.0))
                        .my(px(3.0))
                        .bg(border),
                );
            }
            ChartMenuRow::Item {
                label,
                action,
                checked,
                enabled,
            } => {
                let mut item = div()
                    .id(("chart-menu-item", index))
                    .w_full()
                    .px(px(10.0))
                    .py(px(4.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_color(if enabled { text } else { muted })
                    .when(enabled, |el| el.hover(move |s| s.bg(hover)));
                if let Some(on) = checked {
                    item = item.child(
                        div()
                            .w(px(10.0))
                            .flex()
                            .justify_center()
                            .child(SharedString::from(if on { "✓" } else { "" })),
                    );
                }
                item = item.child(SharedString::from(label));
                if enabled {
                    let on_action = on_action.clone();
                    item = item.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_action(action, window, cx);
                    });
                }
                panel = panel.child(item);
            }
        }
    }

    deferred(
        anchored()
            .position(position)
            .snap_to_window_with_margin(px(6.0))
            .child(panel),
    )
    .with_priority(2)
    .into_any_element()
}

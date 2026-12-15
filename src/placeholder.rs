//! The stand-in for a panel the host cannot provide.
//!
//! A saved layout names panels, and a panel can go missing between two runs:
//! an extension was uninstalled, a feature is not built in, a plugin failed
//! to load. Dropping the entry would quietly rewrite the user's layout the
//! next time it is saved, so instead the entry is kept and something has to
//! be drawn in its place:
//!
//! - in the dock, [`crate::geometry::GeometryDockSkin`] answers the kit's
//!   `build_placeholder` hook with [`MissingPanel`], which answers `dump`
//!   with the [`PanelState`] it was handed, so a save after a load writes the
//!   entry back unchanged;
//! - in a sidebar or a floating pane, the saved entry stays in the state and
//!   [`missing_panel_view`] fills its tab and its slide-out.
//!
//! Lace-styled rather than a bare message: the placeholder sits in the
//! theme's panel colours with its own radius, so a layout missing one
//! extension still looks like the application.

use gpui_kit::base::dock::{PanelEvent, PanelState};
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::gpui::{
    div, px, AnyElement, App, Context, Div, EventEmitter, FocusHandle,
    Focusable, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window,
};

/// What a dock panel this build cannot construct is called in a saved
/// layout: the placeholder stands in for one that had its own name, and
/// keeps that name in the state it was given.
pub const MISSING_PANEL_NAME: &str = "lace.missing_panel";

/// The body both halves of the placeholder draw: the name that is missing
/// and what it means, in the theme's own colours.
fn body(title: impl Into<SharedString>, detail: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    let title: SharedString = title.into();
    let detail: SharedString = detail.into();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .p(px(14.))
        .text_size(px(12.))
        .text_color(theme.colors.muted_foreground)
        .child(
            div()
                .text_size(px(13.))
                .text_color(theme.colors.foreground)
                .child(title),
        )
        .child(div().child(detail))
        .child(
            div()
                .text_size(px(11.))
                .opacity(0.75)
                .child("Kept in the saved layout; it comes back when the panel does."),
        )
}

/// The placeholder as a plain element, for a sidebar slide-out or a floating
/// pane, where the saved entry lives in [`crate::sidebar`] or
/// [`crate::floating`] rather than in the dock.
pub fn missing_panel_view(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .size_full()
        .rounded(theme.radius)
        .bg(theme.colors.secondary)
        .child(body(title, detail, cx))
        .into_any_element()
}

/// A dockable panel standing in for one this build cannot construct.
///
/// The kit's own placeholder draws nothing at all; this one says which panel
/// is missing, and carries the original [`PanelState`] so the next save
/// writes the same entry back.
pub struct MissingPanel {
    focus_handle: FocusHandle,
    title: SharedString,
    detail: SharedString,
    /// The state this stands in for: `None` for a placeholder a host made for
    /// a key it cannot resolve, where there is no dock state to keep.
    state: Option<PanelState>,
}

impl MissingPanel {
    /// Stand in for a saved dock panel.
    pub fn for_state(state: PanelState, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            title: state.panel_name.clone().into(),
            detail: "This panel is not available in this build.".into(),
            state: Some(state),
        }
    }

    /// Stand in for a panel a saved entry names by key.
    pub fn for_key(key: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            title: key.into(),
            detail: "This panel is not installed.".into(),
            state: None,
        }
    }
}

impl gpui_kit::base::dock::Panel for MissingPanel {
    fn panel_name(&self) -> &'static str {
        MISSING_PANEL_NAME
    }

    /// The saved state, unchanged: this is what keeps the entry through a
    /// load and a save.
    fn dump(&self, _: &App) -> PanelState {
        self.state
            .clone()
            .unwrap_or_else(|| PanelState::new(MISSING_PANEL_NAME))
    }
}

impl gpui_kit::component::dock::Panel for MissingPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.title.clone())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.title.clone()
    }
}

impl EventEmitter<PanelEvent> for MissingPanel {}

impl Focusable for MissingPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for MissingPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        body(self.title.clone(), self.detail.clone(), cx)
    }
}

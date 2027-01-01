//! Lace's dock icons: the tabler outlines PySide Lace draws its tab close
//! box and title-bar buttons with, embedded so no asset source is needed.
//!
//! gpui renders an SVG as a mask in the element's text colour, so each icon
//! takes the colour of the button it sits in, as Lace's tinted icons do.

use std::collections::HashMap;

use gpui_kit::base::dock::PanelId;
use gpui_kit::component::dock::BasePanel;
use gpui_kit::component::Icon;
use gpui_kit::gpui::{
    div, prelude::FluentBuilder as _, rems, App, Entity, Global, IntoElement, ParentElement as _,
    Styled as _,
};

/// One of Lace's dock icons (`lace/resources/lace_icons`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockIcon {
    /// The boxed ✕ on a tab.
    CloseTab,
    /// The title bar's close.
    Close,
    /// Two bars: the area menu.
    TabsMenu,
    /// Pin to a sidebar.
    Pin,
    /// Unpin from a sidebar.
    Unpin,
    /// Pin every tab of the group.
    PinAll,
    /// Float out into a window.
    Float,
    /// Dock a floating window back.
    Dock,
    /// Maximize the area.
    Maximize,
    /// Restore a maximized area.
    Restore,
    /// The list of a group's tabs.
    TabList,
    ChevronLeft,
    ChevronRight,
    /// Fold the left dock away.
    LeftCollapse,
    /// Bring the left dock back.
    LeftExpand,
    /// Fold the right dock away.
    RightCollapse,
    /// Bring the right dock back.
    RightExpand,
    /// Fold the bottom dock away.
    BottomCollapse,
    /// Bring the bottom dock back.
    BottomExpand,
}

impl DockIcon {
    /// Every dock icon.
    pub const ALL: [DockIcon; 19] = [
        Self::CloseTab,
        Self::Close,
        Self::TabsMenu,
        Self::Pin,
        Self::Unpin,
        Self::PinAll,
        Self::Float,
        Self::Dock,
        Self::Maximize,
        Self::Restore,
        Self::TabList,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::LeftCollapse,
        Self::LeftExpand,
        Self::RightCollapse,
        Self::RightExpand,
        Self::BottomCollapse,
        Self::BottomExpand,
    ];

    /// Its stem: the file name in `lace/resources/lace_icons`, and its name
    /// in the icon provider's [`DOCK`](crate::icons::DOCK) set.
    pub fn stem(self) -> &'static str {
        match self {
            Self::CloseTab => "close_tab",
            Self::Close => "close",
            Self::TabsMenu => "tabs_menu",
            Self::Pin => "pin",
            Self::Unpin => "unpin",
            Self::PinAll => "pin_all",
            Self::Float => "float",
            Self::Dock => "dock",
            Self::Maximize => "maximize",
            Self::Restore => "restore",
            Self::TabList => "tab_list",
            Self::ChevronLeft => "chevron_left",
            Self::ChevronRight => "chevron_right",
            Self::LeftCollapse => "left_collapse",
            Self::LeftExpand => "left_expand",
            Self::RightCollapse => "right_collapse",
            Self::RightExpand => "right_expand",
            Self::BottomCollapse => "bottom_collapse",
            Self::BottomExpand => "bottom_expand",
        }
    }

    /// The SVG source.
    pub fn svg(self) -> &'static [u8] {
        match self {
            Self::CloseTab => include_bytes!("icons/close_tab.svg"),
            Self::Close => include_bytes!("icons/close.svg"),
            Self::TabsMenu => include_bytes!("icons/tabs_menu.svg"),
            Self::Pin => include_bytes!("icons/pin.svg"),
            Self::Unpin => include_bytes!("icons/unpin.svg"),
            Self::PinAll => include_bytes!("icons/pin_all.svg"),
            Self::Float => include_bytes!("icons/float.svg"),
            Self::Dock => include_bytes!("icons/dock.svg"),
            Self::Maximize => include_bytes!("icons/maximize.svg"),
            Self::Restore => include_bytes!("icons/restore.svg"),
            Self::TabList => include_bytes!("icons/tab_list.svg"),
            Self::ChevronLeft => include_bytes!("icons/chevron_left.svg"),
            Self::ChevronRight => include_bytes!("icons/chevron_right.svg"),
            Self::LeftCollapse => include_bytes!("icons/left_collapse.svg"),
            Self::LeftExpand => include_bytes!("icons/left_expand.svg"),
            Self::RightCollapse => include_bytes!("icons/right_collapse.svg"),
            Self::RightExpand => include_bytes!("icons/right_expand.svg"),
            Self::BottomCollapse => include_bytes!("icons/bottom_collapse.svg"),
            Self::BottomExpand => include_bytes!("icons/bottom_expand.svg"),
        }
    }

    /// As a gpui-kit icon, for a `Button` or on its own.
    pub fn icon(self) -> Icon {
        Icon::empty().data(self.svg())
    }
}

impl From<DockIcon> for Icon {
    fn from(icon: DockIcon) -> Self {
        icon.icon()
    }
}

/// A tab label with Lace's leading icon: `icon` at 16px, 6px before the text,
/// both growing with the app's font size.
///
/// gpui-kit panels have no icon of their own. A panel with a `tab_name` gets
/// one with [`set_tab_icon`]; one without returns this from its
/// `Panel::title`. The text may shrink, so a cramped tab elides it after the
/// icon.
pub fn tab_label(icon: Option<Icon>, label: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(rems(6. / 16.))
        .when_some(icon, |this, icon| this.child(icon.size(rems(1.)).flex_none()))
        .child(div().flex_shrink(1.).min_w_0().overflow_hidden().child(label))
}

/// The icons panels carry on their tabs, by panel.
#[derive(Default)]
struct TabIcons(HashMap<PanelId, Icon>);

impl Global for TabIcons {}

/// Put `icon` before the name of `panel` wherever Lace shows it: on its dock
/// tab, on its sidebar tab, over its slide-out and on the pane being dragged.
/// `None` takes it off. It can change at any time, and goes with the panel.
///
/// It stands beside the panel's `tab_name`. A panel without one draws its
/// whole label itself, in `Panel::title` ([`tab_label`]).
pub fn set_tab_icon<P: BasePanel>(panel: &Entity<P>, icon: Option<Icon>, cx: &mut App) {
    let id = PanelId::from(panel.entity_id());
    let icons = &mut cx.default_global::<TabIcons>().0;
    let new = match icon {
        Some(icon) => icons.insert(id, icon).is_none(),
        None => {
            icons.remove(&id);
            false
        }
    };
    if new {
        cx.observe_release(panel, move |_, cx| {
            cx.default_global::<TabIcons>().0.remove(&id);
        })
        .detach();
    }
    cx.notify(panel.entity_id());
}

/// The icon [`set_tab_icon`] gave `panel`.
pub fn tab_icon(panel: PanelId, cx: &App) -> Option<Icon> {
    cx.try_global::<TabIcons>()?.0.get(&panel).cloned()
}

#[cfg(test)]
mod tests {
    use super::DockIcon;

    #[test]
    fn every_icon_is_an_svg() {
        for icon in DockIcon::ALL {
            let text = std::str::from_utf8(icon.svg()).unwrap();
            assert!(text.contains("<svg"), "{icon:?}");
        }
    }
}

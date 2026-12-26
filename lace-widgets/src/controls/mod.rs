//! LaceStyle widgets.
//!
//! Every widget is a `RenderOnce` component with a stable id. It tracks its
//! own hover / press / keyboard focus through keyed state, so the view that
//! uses it needs no fields for them, and paints from the installed
//! [`LaceStyle`](crate::style::LaceStyle). [`Interaction::force`] overrides
//! the tracked state — that is how the gallery shows every state at once.

pub mod button;
pub mod check;
pub mod chrome;
pub mod container;
pub mod field;
pub mod margin;
pub mod menu;
pub mod nav;
pub mod range;
pub mod scroll_area;
pub mod status;
pub mod toggle;
pub mod title_bar;
mod interaction;
mod menu_tip;

pub use button::{apply_face, face_div, measure_text, ButtonRow, FoldOrder, Icon, PushButton, ToolButton};
pub use chrome::{frame_line, size_grip, splitter_grip, toolbar_handle, toolbar_separator, Scrollbar, Splitter};
pub use container::{
    frame_box, header_section, item_row_div, menu_section, menu_section_width, menu_separator, popup_panel, tab_div, tool_box_tab, tooltip,
    CollapsibleGroupBox, GroupBox, MenuBarItem, MenuItem, Sort, TabBar, TabClose, TabPosition, TabWidget, ToolBox,
};
pub use check::{check_indicator, radio_indicator, CheckBox, CheckState, RadioButton};
pub use field::{field_div, ComboBox, LineEdit, SpinBox, TextEdit};
pub use interaction::{child_id, Interaction};
pub use margin::Margin;
pub use menu::{
    entry_at, Activation, Check, Menu, MenuAction, MenuEntry, MenuHover, MenuNav, MenuWait, MenuWidget,
    SUBMENU_OPEN_DELAY,
};
#[allow(deprecated)]
pub use menu::SUBMENU_CLOSE_DELAY;
pub use nav::{Breadcrumb, Pagination, Stepper};
pub use range::{round_rect, Dial, DynamicRange, DynamicSlider, ProgressBar, Slider, Ticks};
pub use scroll_area::{ScrollArea, ScrollbarVisibility, SCROLLING_LINGER_MS};
pub use status::{Alert, Avatar, Badge, Link, ProgressRing, Separator, Skeleton, Spinner, Tag};
pub use title_bar::{title_bar_height, TitleBar, TITLE_BAR_HEIGHT};
pub use toggle::{nth_id, Rating, Segmented, Switch};
pub use crate::style::tones::Tone;

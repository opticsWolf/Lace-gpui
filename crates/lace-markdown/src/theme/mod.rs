//! Theme bridge shared by Lace, GPUI and Mordant.

pub mod import;
pub mod mapping;
pub mod palette;
pub mod report;
#[cfg(feature = "syntect")]
pub mod syntect;
pub mod zed;

pub use import::ImportError;
pub use mapping::{RoleMapping, MAPPINGS};
pub use palette::{
    Color, EditorColors, FontStyle, RoleStyle, StatusColors, SyntaxColors, SyntaxPalette,
    SyntaxRole,
};
pub use report::{ConversionReport, DroppedTokenBackground, InferredRole, WeightCollapse};
pub use zed::{
    Appearance, HighlightTheme, HighlightThemeStyle, ZedJsonError, ZedStatusColors,
    ZedSyntaxColors, ZedThemeStyle,
};

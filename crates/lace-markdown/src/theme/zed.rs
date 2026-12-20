//! Zed/GPUI-compatible `HighlightTheme` JSON model.
//!
//! `gpui-component` 1.0's `HighlightTheme` is `#[non_exhaustive]` and its
//! `ThemeStyle` fields are private in the Tree-sitter build, so Lace converts
//! through JSON. This module models the exact serialized shape:
//!
//! ```json
//! {
//!   "name": "Lace midnight",
//!   "appearance": "dark",
//!   "style": {
//!     "editor.background": "#10141d",
//!     "editor.foreground": "#ced3e0",
//!     "error": "#f47171",
//!     "error.background": "#422a32",
//!     "syntax": {
//!       "keyword": { "color": "#6f8ff0" },
//!       "emphasis": { "color": "#ced3e0", "font_style": "italic" },
//!       "emphasis.strong": { "color": "#ced3e0", "font_weight": 700 }
//!     }
//!   }
//! }
//! ```
//!
//! `ThemeStyle` uses `color` (not `foreground`), `font_style` is lowercase
//! (`normal` / `italic` / `underline`) and `font_weight` is a numeric
//! `FontWeightContent` value (100, 200, ..., 900). `appearance` matches GPUI
//! `ThemeMode` (`"light"` / `"dark"`).
//!
//! `editor_background` and friends also accept the snake_case spelling some
//! gpui-component 1.0 builds serialize (the non-Tree-sitter stub omits the
//! dotted renames); the canonical output is always the dotted Zed spelling.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::mapping;
use super::palette::{
    Color, EditorColors, FontStyle, RoleStyle, StatusColors, SyntaxColors, SyntaxPalette,
    SyntaxRole,
};

/// GPUI `ThemeMode` serialization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    Light,
    Dark,
}

impl Appearance {
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

/// Errors from JSON → `SyntaxPalette` conversion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZedJsonError {
    Syntax(String),
    Shape(String),
}

impl fmt::Display for ZedJsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(message) => write!(f, "not JSON: {message}"),
            Self::Shape(message) => write!(f, "not a highlight theme: {message}"),
        }
    }
}

impl std::error::Error for ZedJsonError {}

/// One syntax style, matching GPUI's `ThemeStyle` JSON shape.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZedThemeStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_style: Option<FontStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u16>,
}

impl ZedThemeStyle {
    pub fn from_role(style: &RoleStyle) -> Self {
        Self {
            color: Some(style.foreground),
            font_style: style.font_style,
            font_weight: style.font_weight.map(normalize_gpui_weight),
        }
    }

    pub fn into_role(self, fallback_foreground: Color) -> RoleStyle {
        let font_style = match self.font_style {
            Some(FontStyle::Normal) => None,
            other => other,
        };
        RoleStyle {
            foreground: self.color.unwrap_or(fallback_foreground),
            font_style,
            font_weight: self.font_weight.map(normalize_gpui_weight),
        }
    }
}

/// GPUI's `FontWeightContent` is a `serde_repr` over 100..=900 in steps of
/// 100; keep arbitrary palette weights valid for GPUI JSON.
fn normalize_gpui_weight(weight: u16) -> u16 {
    let clamped = weight.clamp(100, 900);
    let step = ((clamped - 100) as f64 / 100.0).round() as u16;
    100 + step.min(8) * 100
}

/// All 41 syntax roles with GPUI `Option` fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZedSyntaxColors {
    pub attribute: Option<ZedThemeStyle>,
    pub boolean: Option<ZedThemeStyle>,
    pub comment: Option<ZedThemeStyle>,
    #[serde(rename = "comment.doc")]
    pub comment_doc: Option<ZedThemeStyle>,
    pub constant: Option<ZedThemeStyle>,
    pub constructor: Option<ZedThemeStyle>,
    pub embedded: Option<ZedThemeStyle>,
    pub emphasis: Option<ZedThemeStyle>,
    #[serde(rename = "emphasis.strong")]
    pub emphasis_strong: Option<ZedThemeStyle>,
    #[serde(rename = "enum")]
    pub enum_: Option<ZedThemeStyle>,
    pub function: Option<ZedThemeStyle>,
    pub hint: Option<ZedThemeStyle>,
    pub keyword: Option<ZedThemeStyle>,
    pub label: Option<ZedThemeStyle>,
    #[serde(rename = "link_text")]
    pub link_text: Option<ZedThemeStyle>,
    #[serde(rename = "link_uri")]
    pub link_uri: Option<ZedThemeStyle>,
    pub number: Option<ZedThemeStyle>,
    pub operator: Option<ZedThemeStyle>,
    pub predictive: Option<ZedThemeStyle>,
    pub preproc: Option<ZedThemeStyle>,
    pub primary: Option<ZedThemeStyle>,
    pub property: Option<ZedThemeStyle>,
    pub punctuation: Option<ZedThemeStyle>,
    #[serde(rename = "punctuation.bracket")]
    pub punctuation_bracket: Option<ZedThemeStyle>,
    #[serde(rename = "punctuation.delimiter")]
    pub punctuation_delimiter: Option<ZedThemeStyle>,
    #[serde(rename = "punctuation.list_marker")]
    pub punctuation_list_marker: Option<ZedThemeStyle>,
    #[serde(rename = "punctuation.special")]
    pub punctuation_special: Option<ZedThemeStyle>,
    pub string: Option<ZedThemeStyle>,
    #[serde(rename = "string.escape")]
    pub string_escape: Option<ZedThemeStyle>,
    #[serde(rename = "string.regex")]
    pub string_regex: Option<ZedThemeStyle>,
    #[serde(rename = "string.special")]
    pub string_special: Option<ZedThemeStyle>,
    #[serde(rename = "string.special.symbol")]
    pub string_special_symbol: Option<ZedThemeStyle>,
    pub tag: Option<ZedThemeStyle>,
    #[serde(rename = "tag.doctype")]
    pub tag_doctype: Option<ZedThemeStyle>,
    #[serde(rename = "text.code.span")]
    pub text_code_span: Option<ZedThemeStyle>,
    #[serde(rename = "text.literal")]
    pub text_literal: Option<ZedThemeStyle>,
    pub title: Option<ZedThemeStyle>,
    #[serde(rename = "type")]
    pub type_: Option<ZedThemeStyle>,
    pub variable: Option<ZedThemeStyle>,
    #[serde(rename = "variable.special")]
    pub variable_special: Option<ZedThemeStyle>,
    pub variant: Option<ZedThemeStyle>,
}

impl ZedSyntaxColors {
    pub fn from_syntax(syntax: &SyntaxColors) -> Self {
        Self {
            attribute: Some(ZedThemeStyle::from_role(&syntax.attribute)),
            boolean: Some(ZedThemeStyle::from_role(&syntax.boolean)),
            comment: Some(ZedThemeStyle::from_role(&syntax.comment)),
            comment_doc: Some(ZedThemeStyle::from_role(&syntax.comment_doc)),
            constant: Some(ZedThemeStyle::from_role(&syntax.constant)),
            constructor: Some(ZedThemeStyle::from_role(&syntax.constructor)),
            embedded: Some(ZedThemeStyle::from_role(&syntax.embedded)),
            emphasis: Some(ZedThemeStyle::from_role(&syntax.emphasis)),
            emphasis_strong: Some(ZedThemeStyle::from_role(&syntax.emphasis_strong)),
            enum_: Some(ZedThemeStyle::from_role(&syntax.enum_)),
            function: Some(ZedThemeStyle::from_role(&syntax.function)),
            hint: Some(ZedThemeStyle::from_role(&syntax.hint)),
            keyword: Some(ZedThemeStyle::from_role(&syntax.keyword)),
            label: Some(ZedThemeStyle::from_role(&syntax.label)),
            link_text: Some(ZedThemeStyle::from_role(&syntax.link_text)),
            link_uri: Some(ZedThemeStyle::from_role(&syntax.link_uri)),
            number: Some(ZedThemeStyle::from_role(&syntax.number)),
            operator: Some(ZedThemeStyle::from_role(&syntax.operator)),
            predictive: Some(ZedThemeStyle::from_role(&syntax.predictive)),
            preproc: Some(ZedThemeStyle::from_role(&syntax.preproc)),
            primary: Some(ZedThemeStyle::from_role(&syntax.primary)),
            property: Some(ZedThemeStyle::from_role(&syntax.property)),
            punctuation: Some(ZedThemeStyle::from_role(&syntax.punctuation)),
            punctuation_bracket: Some(ZedThemeStyle::from_role(&syntax.punctuation_bracket)),
            punctuation_delimiter: Some(ZedThemeStyle::from_role(&syntax.punctuation_delimiter)),
            punctuation_list_marker: Some(ZedThemeStyle::from_role(
                &syntax.punctuation_list_marker,
            )),
            punctuation_special: Some(ZedThemeStyle::from_role(&syntax.punctuation_special)),
            string: Some(ZedThemeStyle::from_role(&syntax.string)),
            string_escape: Some(ZedThemeStyle::from_role(&syntax.string_escape)),
            string_regex: Some(ZedThemeStyle::from_role(&syntax.string_regex)),
            string_special: Some(ZedThemeStyle::from_role(&syntax.string_special)),
            string_special_symbol: Some(ZedThemeStyle::from_role(&syntax.string_special_symbol)),
            tag: Some(ZedThemeStyle::from_role(&syntax.tag)),
            tag_doctype: Some(ZedThemeStyle::from_role(&syntax.tag_doctype)),
            text_code_span: Some(ZedThemeStyle::from_role(&syntax.text_code_span)),
            text_literal: Some(ZedThemeStyle::from_role(&syntax.text_literal)),
            title: Some(ZedThemeStyle::from_role(&syntax.title)),
            type_: Some(ZedThemeStyle::from_role(&syntax.type_)),
            variable: Some(ZedThemeStyle::from_role(&syntax.variable)),
            variable_special: Some(ZedThemeStyle::from_role(&syntax.variable_special)),
            variant: Some(ZedThemeStyle::from_role(&syntax.variant)),
        }
    }

    pub fn get(&self, role: SyntaxRole) -> Option<&ZedThemeStyle> {
        match role {
            SyntaxRole::Attribute => self.attribute.as_ref(),
            SyntaxRole::Boolean => self.boolean.as_ref(),
            SyntaxRole::Comment => self.comment.as_ref(),
            SyntaxRole::CommentDoc => self.comment_doc.as_ref(),
            SyntaxRole::Constant => self.constant.as_ref(),
            SyntaxRole::Constructor => self.constructor.as_ref(),
            SyntaxRole::Embedded => self.embedded.as_ref(),
            SyntaxRole::Emphasis => self.emphasis.as_ref(),
            SyntaxRole::EmphasisStrong => self.emphasis_strong.as_ref(),
            SyntaxRole::Enum => self.enum_.as_ref(),
            SyntaxRole::Function => self.function.as_ref(),
            SyntaxRole::Hint => self.hint.as_ref(),
            SyntaxRole::Keyword => self.keyword.as_ref(),
            SyntaxRole::Label => self.label.as_ref(),
            SyntaxRole::LinkText => self.link_text.as_ref(),
            SyntaxRole::LinkUri => self.link_uri.as_ref(),
            SyntaxRole::Number => self.number.as_ref(),
            SyntaxRole::Operator => self.operator.as_ref(),
            SyntaxRole::Predictive => self.predictive.as_ref(),
            SyntaxRole::Preproc => self.preproc.as_ref(),
            SyntaxRole::Primary => self.primary.as_ref(),
            SyntaxRole::Property => self.property.as_ref(),
            SyntaxRole::Punctuation => self.punctuation.as_ref(),
            SyntaxRole::PunctuationBracket => self.punctuation_bracket.as_ref(),
            SyntaxRole::PunctuationDelimiter => self.punctuation_delimiter.as_ref(),
            SyntaxRole::PunctuationListMarker => self.punctuation_list_marker.as_ref(),
            SyntaxRole::PunctuationSpecial => self.punctuation_special.as_ref(),
            SyntaxRole::String => self.string.as_ref(),
            SyntaxRole::StringEscape => self.string_escape.as_ref(),
            SyntaxRole::StringRegex => self.string_regex.as_ref(),
            SyntaxRole::StringSpecial => self.string_special.as_ref(),
            SyntaxRole::StringSpecialSymbol => self.string_special_symbol.as_ref(),
            SyntaxRole::Tag => self.tag.as_ref(),
            SyntaxRole::TagDoctype => self.tag_doctype.as_ref(),
            SyntaxRole::TextCodeSpan => self.text_code_span.as_ref(),
            SyntaxRole::TextLiteral => self.text_literal.as_ref(),
            SyntaxRole::Title => self.title.as_ref(),
            SyntaxRole::Type => self.type_.as_ref(),
            SyntaxRole::Variable => self.variable.as_ref(),
            SyntaxRole::VariableSpecial => self.variable_special.as_ref(),
            SyntaxRole::Variant => self.variant.as_ref(),
        }
    }

    /// Resolve the Zed syntax table into a complete `SyntaxColors`, mirroring
    /// GPUI's inherited-style behavior: missing roles use their documented
    /// fallback chain, then the editor foreground.
    pub fn resolve(&self, foreground: Color) -> SyntaxColors {
        fn resolve(
            colors: &ZedSyntaxColors,
            role: SyntaxRole,
            foreground: Color,
            depth: usize,
        ) -> RoleStyle {
            if let Some(style) = colors.get(role) {
                return style.clone().into_role(foreground);
            }
            if depth < 8 {
                for fallback in mapping::mapping(role).fallbacks {
                    // Only infer from a fallback that is itself present or can
                    // resolve, terminating at foreground.
                    if colors.get(*fallback).is_some() {
                        return resolve(colors, *fallback, foreground, depth + 1);
                    }
                }
                for fallback in mapping::mapping(role).fallbacks {
                    if mapping::mapping(*fallback).fallbacks.first().is_some() {
                        return resolve(colors, *fallback, foreground, depth + 1);
                    }
                }
            }
            if matches!(role, SyntaxRole::Emphasis) {
                return RoleStyle::italic(foreground);
            }
            if matches!(role, SyntaxRole::EmphasisStrong) {
                return RoleStyle::bold(foreground);
            }
            RoleStyle::new(foreground)
        }

        let mut syntax = SyntaxColors::monochrome(foreground);
        for role in SyntaxRole::ALL {
            syntax.set(role, resolve(self, role, foreground, 0));
        }
        syntax
    }
}

/// GPUI `StatusColors`, flattened into `HighlightThemeStyle`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZedStatusColors {
    pub error: Option<Color>,
    #[serde(rename = "error.background")]
    pub error_background: Option<Color>,
    #[serde(rename = "error.border")]
    pub error_border: Option<Color>,
    pub warning: Option<Color>,
    #[serde(rename = "warning.background")]
    pub warning_background: Option<Color>,
    #[serde(rename = "warning.border")]
    pub warning_border: Option<Color>,
    pub info: Option<Color>,
    #[serde(rename = "info.background")]
    pub info_background: Option<Color>,
    #[serde(rename = "info.border")]
    pub info_border: Option<Color>,
    pub success: Option<Color>,
    #[serde(rename = "success.background")]
    pub success_background: Option<Color>,
    #[serde(rename = "success.border")]
    pub success_border: Option<Color>,
    pub hint: Option<Color>,
    #[serde(rename = "hint.background")]
    pub hint_background: Option<Color>,
    #[serde(rename = "hint.border")]
    pub hint_border: Option<Color>,
    pub created: Option<Color>,
    pub modified: Option<Color>,
    pub deleted: Option<Color>,
}

impl ZedStatusColors {
    pub fn from_status(status: &StatusColors) -> Self {
        Self {
            error: Some(status.error),
            error_background: Some(status.error_background),
            error_border: Some(status.error_border),
            warning: Some(status.warning),
            warning_background: Some(status.warning_background),
            warning_border: Some(status.warning_border),
            info: Some(status.info),
            info_background: Some(status.info_background),
            info_border: Some(status.info_border),
            success: Some(status.success),
            success_background: Some(status.success_background),
            success_border: Some(status.success_border),
            hint: Some(status.hint),
            hint_background: Some(status.hint_background),
            hint_border: Some(status.hint_border),
            created: Some(status.created),
            modified: Some(status.modified),
            deleted: Some(status.deleted),
        }
    }

    fn apply_to(&self, fallback: StatusColors) -> StatusColors {
        StatusColors {
            error: self.error.unwrap_or(fallback.error),
            error_background: self.error_background.unwrap_or(fallback.error_background),
            error_border: self.error_border.unwrap_or(fallback.error_border),
            warning: self.warning.unwrap_or(fallback.warning),
            warning_background: self.warning_background.unwrap_or(fallback.warning_background),
            warning_border: self.warning_border.unwrap_or(fallback.warning_border),
            info: self.info.unwrap_or(fallback.info),
            info_background: self.info_background.unwrap_or(fallback.info_background),
            info_border: self.info_border.unwrap_or(fallback.info_border),
            success: self.success.unwrap_or(fallback.success),
            success_background: self.success_background.unwrap_or(fallback.success_background),
            success_border: self.success_border.unwrap_or(fallback.success_border),
            hint: self.hint.unwrap_or(fallback.hint),
            hint_background: self.hint_background.unwrap_or(fallback.hint_background),
            hint_border: self.hint_border.unwrap_or(fallback.hint_border),
            created: self.created.unwrap_or(fallback.created),
            modified: self.modified.unwrap_or(fallback.modified),
            deleted: self.deleted.unwrap_or(fallback.deleted),
        }
    }
}

/// GPUI `HighlightThemeStyle` JSON shape.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HighlightThemeStyle {
    #[serde(
        rename = "editor.background",
        alias = "editor_background",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub editor_background: Option<Color>,
    #[serde(
        rename = "editor.foreground",
        alias = "editor_foreground",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub editor_foreground: Option<Color>,
    #[serde(
        rename = "editor.active_line.background",
        alias = "editor_active_line",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub editor_active_line: Option<Color>,
    #[serde(
        rename = "editor.line_number",
        alias = "editor_line_number",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub editor_line_number: Option<Color>,
    #[serde(
        rename = "editor.active_line_number",
        alias = "editor_active_line_number",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub editor_active_line_number: Option<Color>,
    #[serde(
        rename = "editor.invisible",
        alias = "editor_invisible",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub editor_invisible: Option<Color>,
    #[serde(
        rename = "editor.gutter.background",
        alias = "editor_gutter_background",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub editor_gutter_background: Option<Color>,
    #[serde(flatten)]
    pub status: ZedStatusColors,
    #[serde(rename = "syntax", default)]
    pub syntax: ZedSyntaxColors,
}

impl HighlightThemeStyle {
    pub fn from_palette(palette: &SyntaxPalette) -> Self {
        Self {
            editor_background: Some(palette.editor.background),
            editor_foreground: Some(palette.editor.foreground),
            editor_active_line: Some(palette.editor.active_line),
            editor_line_number: Some(palette.editor.line_number),
            editor_active_line_number: Some(palette.editor.active_line_number),
            editor_invisible: Some(palette.editor.invisible),
            editor_gutter_background: Some(palette.editor.gutter),
            status: ZedStatusColors::from_status(&palette.status),
            syntax: ZedSyntaxColors::from_syntax(&palette.syntax),
        }
    }
}

/// GPUI/Zed `HighlightTheme`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HighlightTheme {
    pub name: String,
    #[serde(default)]
    pub appearance: Appearance,
    pub style: HighlightThemeStyle,
}

impl HighlightTheme {
    /// Build the JSON model from a canonical palette.
    pub fn from_palette(
        palette: &SyntaxPalette,
        name: impl Into<String>,
        appearance: Appearance,
    ) -> Self {
        Self {
            name: name.into(),
            appearance,
            style: HighlightThemeStyle::from_palette(palette),
        }
    }

    /// Read a canonical palette back from the modeled fields.
    ///
    /// Missing editor/status fields fall back to appearance-appropriate
    /// defaults; missing syntax roles fall back through the documented
    /// role chains, then the editor foreground.
    pub fn to_palette(&self) -> SyntaxPalette {
        let dark = self.appearance.is_dark();
        let defaults = EditorColors::defaults_for(dark);
        let background = self.style.editor_background.unwrap_or(defaults.background);
        let foreground = self.style.editor_foreground.unwrap_or({
            if dark {
                Color::rgb(0xd4, 0xd4, 0xd4)
            } else {
                Color::rgb(0x1f, 0x1f, 0x1f)
            }
        });
        let editor = EditorColors {
            background,
            foreground,
            active_line: self
                .style
                .editor_active_line
                .unwrap_or_else(|| background.mix(foreground, 0.06)),
            line_number: self
                .style
                .editor_line_number
                .unwrap_or_else(|| background.mix(foreground, 0.55)),
            active_line_number: self.style.editor_active_line_number.unwrap_or(foreground),
            gutter: self
                .style
                .editor_gutter_background
                .unwrap_or(background),
            invisible: self
                .style
                .editor_invisible
                .unwrap_or_else(|| background.mix(foreground, 0.45)),
            caret: None,
            selection: None,
        };
        let syntax = self.style.syntax.resolve(foreground);
        let fallback_status = StatusColors::from_foregrounds(
            background,
            syntax.tag.foreground,
            syntax
                .constant
                .foreground
                .mix(syntax.number.foreground, 0.5),
            syntax.type_.foreground,
            syntax.string.foreground,
            syntax.comment.foreground.mix(syntax.type_.foreground, 0.3),
        );
        let status = self.style.status.apply_to(fallback_status);
        SyntaxPalette {
            editor,
            status,
            syntax,
        }
    }

    pub fn to_json_value(&self) -> Value {
        serde_json::to_value(self).expect("HighlightTheme serializes to JSON")
    }
}

/// `SyntaxPalette` → Zed/GPUI `HighlightTheme` JSON model.
pub fn palette_to_highlight_theme(
    palette: &SyntaxPalette,
    name: impl Into<String>,
    appearance: Appearance,
) -> HighlightTheme {
    HighlightTheme::from_palette(palette, name, appearance)
}

/// `SyntaxPalette` → GPUI-ready JSON value.
pub fn palette_to_json_value(
    palette: &SyntaxPalette,
    name: impl Into<String>,
    appearance: Appearance,
) -> Value {
    palette_to_highlight_theme(palette, name, appearance).to_json_value()
}

/// `SyntaxPalette` → pretty JSON string.
pub fn palette_to_json_string(
    palette: &SyntaxPalette,
    name: impl Into<String>,
    appearance: Appearance,
) -> Result<String, ZedJsonError> {
    serde_json::to_string_pretty(&palette_to_highlight_theme(palette, name, appearance))
        .map_err(|e| ZedJsonError::Syntax(e.to_string()))
}

/// JSON value → the strongly typed Zed/GPUI model.
pub fn highlight_theme_from_json_value(value: &Value) -> Result<HighlightTheme, ZedJsonError> {
    serde_json::from_value(value.clone()).map_err(|e| ZedJsonError::Shape(e.to_string()))
}

/// JSON string → the strongly typed Zed/GPUI model.
pub fn highlight_theme_from_json_str(text: &str) -> Result<HighlightTheme, ZedJsonError> {
    serde_json::from_str(text).map_err(|e| ZedJsonError::Syntax(e.to_string()))
}

/// JSON value → `SyntaxPalette`.
pub fn palette_from_json_value(value: &Value) -> Result<SyntaxPalette, ZedJsonError> {
    Ok(highlight_theme_from_json_value(value)?.to_palette())
}

/// JSON string → `SyntaxPalette`.
pub fn palette_from_json_str(text: &str) -> Result<SyntaxPalette, ZedJsonError> {
    Ok(highlight_theme_from_json_str(text)?.to_palette())
}

/// `HighlightTheme` → `SyntaxPalette`.
pub fn highlight_theme_to_palette(theme: &HighlightTheme) -> SyntaxPalette {
    theme.to_palette()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_normalize_to_gpui_steps() {
        assert_eq!(normalize_gpui_weight(650), 700);
        assert_eq!(normalize_gpui_weight(0), 100);
        assert_eq!(normalize_gpui_weight(999), 900);
        assert_eq!(normalize_gpui_weight(400), 400);
    }

    #[test]
    fn appearance_serializes_like_gpui_theme_mode() {
        assert_eq!(
            serde_json::to_value(Appearance::Light).unwrap(),
            serde_json::json!("light")
        );
        assert_eq!(
            serde_json::to_value(Appearance::Dark).unwrap(),
            serde_json::json!("dark")
        );
    }

    #[test]
    fn json_shape_matches_gpui_highlight_theme() {
        let palette = SyntaxPalette::default();
        let value = palette_to_json_value(&palette, "Lace test", Appearance::Dark);
        assert_eq!(value["name"], "Lace test");
        assert_eq!(value["appearance"], "dark");
        let style = value["style"].as_object().unwrap();
        for key in [
            "editor.background",
            "editor.foreground",
            "editor.active_line.background",
            "editor.line_number",
            "editor.active_line_number",
            "editor.gutter.background",
            "editor.invisible",
            "error",
            "error.background",
            "error.border",
            "created",
            "modified",
            "deleted",
            "syntax",
        ] {
            assert!(style.contains_key(key), "style missing {key}");
        }
        let syntax = style["syntax"].as_object().unwrap();
        assert_eq!(syntax.len(), 41);
        assert!(syntax.contains_key("comment.doc"));
        assert!(syntax.contains_key("emphasis.strong"));
        assert!(syntax.contains_key("text.code.span"));
        let emphasis = &syntax["emphasis"];
        assert_eq!(emphasis["font_style"], "italic");
        let strong = &syntax["emphasis.strong"];
        assert_eq!(strong["font_weight"], 700);
        assert!(syntax["keyword"]["color"].is_string());
    }

    #[test]
    fn palette_json_round_trip_is_lossless_for_modeled_fields() {
        let mut palette = SyntaxPalette::default();
        palette.editor.background = Color::rgb(16, 20, 29);
        palette.editor.foreground = Color::rgb(206, 211, 224);
        palette.syntax.keyword = RoleStyle::new(Color::rgb(111, 143, 240));
        palette.syntax.string = RoleStyle::new(Color::rgb(152, 195, 121));
        palette.syntax.comment = RoleStyle::new(Color::rgb(133, 140, 158));
        palette.syntax.emphasis =
            RoleStyle::italic(Color::rgb(206, 211, 224));
        palette.syntax.emphasis_strong =
            RoleStyle::bold(Color::rgb(206, 211, 224));
        let value = palette_to_json_value(&palette, "Lace test", Appearance::Dark);
        let back = palette_from_json_value(&value).unwrap();
        assert_eq!(back.editor.background, palette.editor.background);
        assert_eq!(back.editor.foreground, palette.editor.foreground);
        assert_eq!(back.editor.active_line, palette.editor.active_line);
        assert_eq!(back.editor.line_number, palette.editor.line_number);
        assert_eq!(back.editor.active_line_number, palette.editor.active_line_number);
        assert_eq!(back.editor.gutter, palette.editor.gutter);
        assert_eq!(back.editor.invisible, palette.editor.invisible);
        assert_eq!(back.status, palette.status);
        assert_eq!(back.syntax, palette.syntax);
    }

    #[test]
    fn missing_roles_infer_from_fallbacks() {
        let value = serde_json::json!({
            "name": "Partial",
            "appearance": "dark",
            "style": {
                "editor.background": "#101010",
                "editor.foreground": "#e0e0e0",
                "syntax": {
                    "string": { "color": "#00ff00" },
                    "comment": { "color": "#808080" }
                }
            }
        });
        let palette = palette_from_json_value(&value).unwrap();
        assert_eq!(palette.syntax.string.foreground, Color::rgb(0, 255, 0));
        assert_eq!(
            palette.syntax.string_escape.foreground,
            Color::rgb(0, 255, 0)
        );
        assert_eq!(palette.syntax.comment_doc.foreground, Color::rgb(128, 128, 128));
        assert_eq!(palette.syntax.keyword.foreground, Color::rgb(224, 224, 224));
        assert_eq!(palette.syntax.emphasis.font_style, Some(FontStyle::Italic));
    }

    #[test]
    fn snake_case_editor_aliases_are_accepted() {
        let value = serde_json::json!({
            "name": "Stub",
            "appearance": "light",
            "style": {
                "editor_background": "#ffffff",
                "editor_foreground": "#111111",
                "syntax": {}
            }
        });
        let palette = palette_from_json_value(&value).unwrap();
        assert_eq!(palette.editor.background, Color::rgb(255, 255, 255));
        assert_eq!(palette.editor.foreground, Color::rgb(17, 17, 17));
    }
}

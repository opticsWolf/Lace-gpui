//! Canonical Lace syntax palette.
//!
//! `SyntaxPalette` is the single source of truth for editor, status and
//! syntax-role colours. It mirrors GPUI `HighlightThemeStyle` / `SyntaxColors`
//! semantics but stays independent of GPUI and serde-friendly.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An sRGB colour with alpha, stored as `[r, g, b, a]` bytes.
///
/// Serializes as a CSS hex string (`#rrggbb` or `#rrggbbaa`), matching the
/// colour representation GPUI's `Hsla` serde uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Color(pub [u8; 4]);

impl Color {
    pub const BLACK: Self = Self([0, 0, 0, 255]);
    pub const WHITE: Self = Self([255, 255, 255, 255]);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self([r, g, b, a])
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b, 255])
    }

    pub const fn from_rgba(rgba: [u8; 4]) -> Self {
        Self(rgba)
    }

    pub const fn to_rgba(self) -> [u8; 4] {
        self.0
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self([self.0[0], self.0[1], self.0[2], a])
    }

    pub const fn opaque(self) -> Self {
        self.with_alpha(255)
    }

    pub const fn is_opaque(self) -> bool {
        self.0[3] == 255
    }

    /// Format as `#rrggbb` when opaque, `#rrggbbaa` otherwise.
    pub fn hex(self) -> String {
        if self.0[3] == 255 {
            format!("#{:02x}{:02x}{:02x}", self.0[0], self.0[1], self.0[2])
        } else {
            format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                self.0[0], self.0[1], self.0[2], self.0[3]
            )
        }
    }

    /// Parse `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa` (the `#` is optional).
    pub fn parse_hex(text: &str) -> Option<Self> {
        let t = text.trim();
        let digits = t.strip_prefix('#').unwrap_or(t);
        if !matches!(digits.len(), 3 | 4 | 6 | 8)
            || !digits.chars().all(|c| c.is_ascii_hexdigit())
        {
            return None;
        }
        let nibble = |c: u8| -> Option<u8> {
            (c as char).to_digit(16).map(|v| v as u8)
        };
        let b = digits.as_bytes();
        let (r, g, bl, a) = match digits.len() {
            3 => {
                let r = nibble(b[0])? * 17;
                let g = nibble(b[1])? * 17;
                let bl = nibble(b[2])? * 17;
                (r, g, bl, 255)
            }
            4 => {
                let r = nibble(b[0])? * 17;
                let g = nibble(b[1])? * 17;
                let bl = nibble(b[2])? * 17;
                let a = nibble(b[3])? * 17;
                (r, g, bl, a)
            }
            6 => {
                let byte = |i: usize| -> Option<u8> {
                    Some(nibble(b[i])? * 16 + nibble(b[i + 1])?)
                };
                (byte(0)?, byte(2)?, byte(4)?, 255)
            }
            8 => {
                let byte = |i: usize| -> Option<u8> {
                    Some(nibble(b[i])? * 16 + nibble(b[i + 1])?)
                };
                (byte(0)?, byte(2)?, byte(4)?, byte(6)?)
            }
            _ => unreachable!(),
        };
        Some(Self([r, g, bl, a]))
    }

    /// Blend `self` toward `other` by `t` in `0.0..=1.0`, channel by channel.
    ///
    /// This is a small, dependency-free fallback used for derived/imported
    /// surfaces. Lace's engine performs its real mixing in OKLab; the pure
    /// crate only needs deterministic sensible defaults.
    pub fn mix(self, other: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        let ch = |a: u8, b: u8| -> u8 {
            (a as f64 + (b as f64 - a as f64) * t).round().clamp(0.0, 255.0) as u8
        };
        Self([
            ch(self.0[0], other.0[0]),
            ch(self.0[1], other.0[1]),
            ch(self.0[2], other.0[2]),
            ch(self.0[3], other.0[3]),
        ])
    }

    /// Relative luminance (WCAG 2.x), compositing translucent colours over
    /// opaque black only as a last resort; import/fallback colours are opaque.
    pub fn luminance(self) -> f64 {
        fn lin(c: u8) -> f64 {
            let c = c as f64 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * lin(self.0[0]) + 0.7152 * lin(self.0[1]) + 0.0722 * lin(self.0[2])
    }

    /// WCAG contrast ratio against an opaque background.
    pub fn contrast_against(self, bg: Self) -> f64 {
        let fg = if self.0[3] == 255 {
            self
        } else {
            self.composite_over(bg)
        };
        let (a, b) = (fg.luminance(), bg.luminance());
        let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn composite_over(self, bg: Self) -> Self {
        let t = self.0[3] as f64 / 255.0;
        let ch = |f: u8, b: u8| -> u8 {
            (f as f64 * t + b as f64 * (1.0 - t)).round().clamp(0.0, 255.0) as u8
        };
        Self([
            ch(self.0[0], bg.0[0]),
            ch(self.0[1], bg.0[1]),
            ch(self.0[2], bg.0[2]),
            255,
        ])
    }
}

impl Default for Color {
    fn default() -> Self {
        Self::rgb(0, 0, 0)
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex())
    }
}

impl FromStr for Color {
    type Err = ColorParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_hex(s).ok_or(ColorParseError)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorParseError;

impl fmt::Display for ColorParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected #rgb, #rgba, #rrggbb or #rrggbbaa")
    }
}

impl std::error::Error for ColorParseError {}

impl From<[u8; 4]> for Color {
    fn from(value: [u8; 4]) -> Self {
        Self(value)
    }
}

impl From<Color> for [u8; 4] {
    fn from(value: Color) -> Self {
        value.0
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse_hex(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid colour `{text}`")))
    }
}

/// Font style carried by a syntax role. Mirrors GPUI's `FontStyle` values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontStyle {
    #[default]
    Normal,
    Italic,
    Underline,
}

/// Foreground and optional typographic styling for one syntax role.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RoleStyle {
    pub foreground: Color,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_style: Option<FontStyle>,
    /// Numeric CSS font weight in the GPUI range (100..=900). GPUI keeps
    /// values in steps of 100; Syntect collapses >= 600 to `BOLD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u16>,
}

impl RoleStyle {
    pub const fn new(foreground: Color) -> Self {
        Self {
            foreground,
            font_style: None,
            font_weight: None,
        }
    }

    pub const fn with_font_style(mut self, font_style: FontStyle) -> Self {
        self.font_style = Some(font_style);
        self
    }

    pub const fn with_font_weight(mut self, font_weight: u16) -> Self {
        self.font_weight = Some(font_weight);
        self
    }

    pub const fn italic(foreground: Color) -> Self {
        Self::new(foreground).with_font_style(FontStyle::Italic)
    }

    pub const fn bold(foreground: Color) -> Self {
        Self::new(foreground).with_font_weight(700)
    }
}

impl Default for RoleStyle {
    fn default() -> Self {
        Self::new(Color::default())
    }
}

/// The 41 semantic highlight roles used by GPUI `SyntaxColors`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SyntaxRole {
    Attribute,
    Boolean,
    Comment,
    CommentDoc,
    Constant,
    Constructor,
    Embedded,
    Emphasis,
    EmphasisStrong,
    Enum,
    Function,
    Hint,
    Keyword,
    Label,
    LinkText,
    LinkUri,
    Number,
    Operator,
    Predictive,
    Preproc,
    Primary,
    Property,
    Punctuation,
    PunctuationBracket,
    PunctuationDelimiter,
    PunctuationListMarker,
    PunctuationSpecial,
    String,
    StringEscape,
    StringRegex,
    StringSpecial,
    StringSpecialSymbol,
    Tag,
    TagDoctype,
    TextCodeSpan,
    TextLiteral,
    Title,
    Type,
    Variable,
    VariableSpecial,
    Variant,
}

impl SyntaxRole {
    /// All 41 roles in the same order as GPUI's `HIGHLIGHT_NAMES`.
    pub const ALL: [SyntaxRole; 41] = [
        Self::Attribute,
        Self::Boolean,
        Self::Comment,
        Self::CommentDoc,
        Self::Constant,
        Self::Constructor,
        Self::Embedded,
        Self::Emphasis,
        Self::EmphasisStrong,
        Self::Enum,
        Self::Function,
        Self::Hint,
        Self::Keyword,
        Self::Label,
        Self::LinkText,
        Self::LinkUri,
        Self::Number,
        Self::Operator,
        Self::Predictive,
        Self::Preproc,
        Self::Primary,
        Self::Property,
        Self::Punctuation,
        Self::PunctuationBracket,
        Self::PunctuationDelimiter,
        Self::PunctuationListMarker,
        Self::PunctuationSpecial,
        Self::String,
        Self::StringEscape,
        Self::StringRegex,
        Self::StringSpecial,
        Self::StringSpecialSymbol,
        Self::Tag,
        Self::TagDoctype,
        Self::TextCodeSpan,
        Self::TextLiteral,
        Self::Title,
        Self::Type,
        Self::Variable,
        Self::VariableSpecial,
        Self::Variant,
    ];

    /// The GPUI `SyntaxColors` / Zed JSON key, dotted where GPUI is.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Attribute => "attribute",
            Self::Boolean => "boolean",
            Self::Comment => "comment",
            Self::CommentDoc => "comment.doc",
            Self::Constant => "constant",
            Self::Constructor => "constructor",
            Self::Embedded => "embedded",
            Self::Emphasis => "emphasis",
            Self::EmphasisStrong => "emphasis.strong",
            Self::Enum => "enum",
            Self::Function => "function",
            Self::Hint => "hint",
            Self::Keyword => "keyword",
            Self::Label => "label",
            Self::LinkText => "link_text",
            Self::LinkUri => "link_uri",
            Self::Number => "number",
            Self::Operator => "operator",
            Self::Predictive => "predictive",
            Self::Preproc => "preproc",
            Self::Primary => "primary",
            Self::Property => "property",
            Self::Punctuation => "punctuation",
            Self::PunctuationBracket => "punctuation.bracket",
            Self::PunctuationDelimiter => "punctuation.delimiter",
            Self::PunctuationListMarker => "punctuation.list_marker",
            Self::PunctuationSpecial => "punctuation.special",
            Self::String => "string",
            Self::StringEscape => "string.escape",
            Self::StringRegex => "string.regex",
            Self::StringSpecial => "string.special",
            Self::StringSpecialSymbol => "string.special.symbol",
            Self::Tag => "tag",
            Self::TagDoctype => "tag.doctype",
            Self::TextCodeSpan => "text.code.span",
            Self::TextLiteral => "text.literal",
            Self::Title => "title",
            Self::Type => "type",
            Self::Variable => "variable",
            Self::VariableSpecial => "variable.special",
            Self::Variant => "variant",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.key() == key)
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Attribute => 0,
            Self::Boolean => 1,
            Self::Comment => 2,
            Self::CommentDoc => 3,
            Self::Constant => 4,
            Self::Constructor => 5,
            Self::Embedded => 6,
            Self::Emphasis => 7,
            Self::EmphasisStrong => 8,
            Self::Enum => 9,
            Self::Function => 10,
            Self::Hint => 11,
            Self::Keyword => 12,
            Self::Label => 13,
            Self::LinkText => 14,
            Self::LinkUri => 15,
            Self::Number => 16,
            Self::Operator => 17,
            Self::Predictive => 18,
            Self::Preproc => 19,
            Self::Primary => 20,
            Self::Property => 21,
            Self::Punctuation => 22,
            Self::PunctuationBracket => 23,
            Self::PunctuationDelimiter => 24,
            Self::PunctuationListMarker => 25,
            Self::PunctuationSpecial => 26,
            Self::String => 27,
            Self::StringEscape => 28,
            Self::StringRegex => 29,
            Self::StringSpecial => 30,
            Self::StringSpecialSymbol => 31,
            Self::Tag => 32,
            Self::TagDoctype => 33,
            Self::TextCodeSpan => 34,
            Self::TextLiteral => 35,
            Self::Title => 36,
            Self::Type => 37,
            Self::Variable => 38,
            Self::VariableSpecial => 39,
            Self::Variant => 40,
        }
    }
}

impl fmt::Display for SyntaxRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

/// All 41 syntax roles, keyed exactly as GPUI/Zed names them.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct SyntaxColors {
    pub attribute: RoleStyle,
    pub boolean: RoleStyle,
    pub comment: RoleStyle,
    #[serde(rename = "comment.doc")]
    pub comment_doc: RoleStyle,
    pub constant: RoleStyle,
    pub constructor: RoleStyle,
    pub embedded: RoleStyle,
    pub emphasis: RoleStyle,
    #[serde(rename = "emphasis.strong")]
    pub emphasis_strong: RoleStyle,
    #[serde(rename = "enum")]
    pub enum_: RoleStyle,
    pub function: RoleStyle,
    pub hint: RoleStyle,
    pub keyword: RoleStyle,
    pub label: RoleStyle,
    #[serde(rename = "link_text")]
    pub link_text: RoleStyle,
    #[serde(rename = "link_uri")]
    pub link_uri: RoleStyle,
    pub number: RoleStyle,
    pub operator: RoleStyle,
    pub predictive: RoleStyle,
    pub preproc: RoleStyle,
    pub primary: RoleStyle,
    pub property: RoleStyle,
    pub punctuation: RoleStyle,
    #[serde(rename = "punctuation.bracket")]
    pub punctuation_bracket: RoleStyle,
    #[serde(rename = "punctuation.delimiter")]
    pub punctuation_delimiter: RoleStyle,
    #[serde(rename = "punctuation.list_marker")]
    pub punctuation_list_marker: RoleStyle,
    #[serde(rename = "punctuation.special")]
    pub punctuation_special: RoleStyle,
    pub string: RoleStyle,
    #[serde(rename = "string.escape")]
    pub string_escape: RoleStyle,
    #[serde(rename = "string.regex")]
    pub string_regex: RoleStyle,
    #[serde(rename = "string.special")]
    pub string_special: RoleStyle,
    #[serde(rename = "string.special.symbol")]
    pub string_special_symbol: RoleStyle,
    pub tag: RoleStyle,
    #[serde(rename = "tag.doctype")]
    pub tag_doctype: RoleStyle,
    #[serde(rename = "text.code.span")]
    pub text_code_span: RoleStyle,
    #[serde(rename = "text.literal")]
    pub text_literal: RoleStyle,
    pub title: RoleStyle,
    #[serde(rename = "type")]
    pub type_: RoleStyle,
    pub variable: RoleStyle,
    #[serde(rename = "variable.special")]
    pub variable_special: RoleStyle,
    pub variant: RoleStyle,
}

impl SyntaxColors {
    /// A palette whose every role has `foreground`.
    pub fn monochrome(foreground: Color) -> Self {
        Self {
            attribute: RoleStyle::new(foreground),
            boolean: RoleStyle::new(foreground),
            comment: RoleStyle::new(foreground),
            comment_doc: RoleStyle::new(foreground),
            constant: RoleStyle::new(foreground),
            constructor: RoleStyle::new(foreground),
            embedded: RoleStyle::new(foreground),
            emphasis: RoleStyle::italic(foreground),
            emphasis_strong: RoleStyle::bold(foreground),
            enum_: RoleStyle::new(foreground),
            function: RoleStyle::new(foreground),
            hint: RoleStyle::new(foreground),
            keyword: RoleStyle::new(foreground),
            label: RoleStyle::new(foreground),
            link_text: RoleStyle::new(foreground),
            link_uri: RoleStyle::new(foreground),
            number: RoleStyle::new(foreground),
            operator: RoleStyle::new(foreground),
            predictive: RoleStyle::new(foreground),
            preproc: RoleStyle::new(foreground),
            primary: RoleStyle::new(foreground),
            property: RoleStyle::new(foreground),
            punctuation: RoleStyle::new(foreground),
            punctuation_bracket: RoleStyle::new(foreground),
            punctuation_delimiter: RoleStyle::new(foreground),
            punctuation_list_marker: RoleStyle::new(foreground),
            punctuation_special: RoleStyle::new(foreground),
            string: RoleStyle::new(foreground),
            string_escape: RoleStyle::new(foreground),
            string_regex: RoleStyle::new(foreground),
            string_special: RoleStyle::new(foreground),
            string_special_symbol: RoleStyle::new(foreground),
            tag: RoleStyle::new(foreground),
            tag_doctype: RoleStyle::new(foreground),
            text_code_span: RoleStyle::new(foreground),
            text_literal: RoleStyle::new(foreground),
            title: RoleStyle::new(foreground),
            type_: RoleStyle::new(foreground),
            variable: RoleStyle::new(foreground),
            variable_special: RoleStyle::new(foreground),
            variant: RoleStyle::new(foreground),
        }
    }

    pub fn get(&self, role: SyntaxRole) -> &RoleStyle {
        match role {
            SyntaxRole::Attribute => &self.attribute,
            SyntaxRole::Boolean => &self.boolean,
            SyntaxRole::Comment => &self.comment,
            SyntaxRole::CommentDoc => &self.comment_doc,
            SyntaxRole::Constant => &self.constant,
            SyntaxRole::Constructor => &self.constructor,
            SyntaxRole::Embedded => &self.embedded,
            SyntaxRole::Emphasis => &self.emphasis,
            SyntaxRole::EmphasisStrong => &self.emphasis_strong,
            SyntaxRole::Enum => &self.enum_,
            SyntaxRole::Function => &self.function,
            SyntaxRole::Hint => &self.hint,
            SyntaxRole::Keyword => &self.keyword,
            SyntaxRole::Label => &self.label,
            SyntaxRole::LinkText => &self.link_text,
            SyntaxRole::LinkUri => &self.link_uri,
            SyntaxRole::Number => &self.number,
            SyntaxRole::Operator => &self.operator,
            SyntaxRole::Predictive => &self.predictive,
            SyntaxRole::Preproc => &self.preproc,
            SyntaxRole::Primary => &self.primary,
            SyntaxRole::Property => &self.property,
            SyntaxRole::Punctuation => &self.punctuation,
            SyntaxRole::PunctuationBracket => &self.punctuation_bracket,
            SyntaxRole::PunctuationDelimiter => &self.punctuation_delimiter,
            SyntaxRole::PunctuationListMarker => &self.punctuation_list_marker,
            SyntaxRole::PunctuationSpecial => &self.punctuation_special,
            SyntaxRole::String => &self.string,
            SyntaxRole::StringEscape => &self.string_escape,
            SyntaxRole::StringRegex => &self.string_regex,
            SyntaxRole::StringSpecial => &self.string_special,
            SyntaxRole::StringSpecialSymbol => &self.string_special_symbol,
            SyntaxRole::Tag => &self.tag,
            SyntaxRole::TagDoctype => &self.tag_doctype,
            SyntaxRole::TextCodeSpan => &self.text_code_span,
            SyntaxRole::TextLiteral => &self.text_literal,
            SyntaxRole::Title => &self.title,
            SyntaxRole::Type => &self.type_,
            SyntaxRole::Variable => &self.variable,
            SyntaxRole::VariableSpecial => &self.variable_special,
            SyntaxRole::Variant => &self.variant,
        }
    }

    pub fn get_mut(&mut self, role: SyntaxRole) -> &mut RoleStyle {
        match role {
            SyntaxRole::Attribute => &mut self.attribute,
            SyntaxRole::Boolean => &mut self.boolean,
            SyntaxRole::Comment => &mut self.comment,
            SyntaxRole::CommentDoc => &mut self.comment_doc,
            SyntaxRole::Constant => &mut self.constant,
            SyntaxRole::Constructor => &mut self.constructor,
            SyntaxRole::Embedded => &mut self.embedded,
            SyntaxRole::Emphasis => &mut self.emphasis,
            SyntaxRole::EmphasisStrong => &mut self.emphasis_strong,
            SyntaxRole::Enum => &mut self.enum_,
            SyntaxRole::Function => &mut self.function,
            SyntaxRole::Hint => &mut self.hint,
            SyntaxRole::Keyword => &mut self.keyword,
            SyntaxRole::Label => &mut self.label,
            SyntaxRole::LinkText => &mut self.link_text,
            SyntaxRole::LinkUri => &mut self.link_uri,
            SyntaxRole::Number => &mut self.number,
            SyntaxRole::Operator => &mut self.operator,
            SyntaxRole::Predictive => &mut self.predictive,
            SyntaxRole::Preproc => &mut self.preproc,
            SyntaxRole::Primary => &mut self.primary,
            SyntaxRole::Property => &mut self.property,
            SyntaxRole::Punctuation => &mut self.punctuation,
            SyntaxRole::PunctuationBracket => &mut self.punctuation_bracket,
            SyntaxRole::PunctuationDelimiter => &mut self.punctuation_delimiter,
            SyntaxRole::PunctuationListMarker => &mut self.punctuation_list_marker,
            SyntaxRole::PunctuationSpecial => &mut self.punctuation_special,
            SyntaxRole::String => &mut self.string,
            SyntaxRole::StringEscape => &mut self.string_escape,
            SyntaxRole::StringRegex => &mut self.string_regex,
            SyntaxRole::StringSpecial => &mut self.string_special,
            SyntaxRole::StringSpecialSymbol => &mut self.string_special_symbol,
            SyntaxRole::Tag => &mut self.tag,
            SyntaxRole::TagDoctype => &mut self.tag_doctype,
            SyntaxRole::TextCodeSpan => &mut self.text_code_span,
            SyntaxRole::TextLiteral => &mut self.text_literal,
            SyntaxRole::Title => &mut self.title,
            SyntaxRole::Type => &mut self.type_,
            SyntaxRole::Variable => &mut self.variable,
            SyntaxRole::VariableSpecial => &mut self.variable_special,
            SyntaxRole::Variant => &mut self.variant,
        }
    }

    pub fn set(&mut self, role: SyntaxRole, style: RoleStyle) {
        *self.get_mut(role) = style;
    }

    pub fn iter(&self) -> impl Iterator<Item = (SyntaxRole, &RoleStyle)> {
        SyntaxRole::ALL.into_iter().map(move |role| (role, self.get(role)))
    }
}

impl Default for SyntaxColors {
    fn default() -> Self {
        Self::monochrome(Color::rgb(0xd4, 0xd4, 0xd4))
    }
}

impl std::ops::Index<SyntaxRole> for SyntaxColors {
    type Output = RoleStyle;

    fn index(&self, role: SyntaxRole) -> &Self::Output {
        self.get(role)
    }
}

impl std::ops::IndexMut<SyntaxRole> for SyntaxColors {
    fn index_mut(&mut self, role: SyntaxRole) -> &mut Self::Output {
        self.get_mut(role)
    }
}

/// Editor surface colours (GPUI `HighlightThemeStyle` editor fields plus the
/// optional caret/selection carried for Syntect theme settings).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EditorColors {
    pub background: Color,
    pub foreground: Color,
    pub active_line: Color,
    pub line_number: Color,
    pub active_line_number: Color,
    pub gutter: Color,
    pub invisible: Color,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caret: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Color>,
}

impl Default for EditorColors {
    fn default() -> Self {
        Self {
            background: Color::rgb(0x1e, 0x1e, 0x1e),
            foreground: Color::rgb(0xd4, 0xd4, 0xd4),
            active_line: Color::rgb(0x2a, 0x2a, 0x2a),
            line_number: Color::rgb(0x85, 0x85, 0x85),
            active_line_number: Color::rgb(0xc6, 0xc6, 0xc6),
            gutter: Color::rgb(0x1e, 0x1e, 0x1e),
            invisible: Color::rgb(0x5a, 0x5a, 0x5a),
            caret: Some(Color::rgb(0xd4, 0xd4, 0xd4)),
            selection: Some(Color::rgb(0x26, 0x4f, 0x78)),
        }
    }
}

impl EditorColors {
    /// Editor defaults for a light or dark surface, with readable fallbacks
    /// for every optional Zed field.
    pub fn defaults_for(dark: bool) -> Self {
        let bg = if dark {
            Color::rgb(0x1e, 0x1e, 0x1e)
        } else {
            Color::rgb(0xff, 0xff, 0xff)
        };
        let fg = if dark {
            Color::rgb(0xd4, 0xd4, 0xd4)
        } else {
            Color::rgb(0x1f, 0x1f, 0x1f)
        };
        Self {
            background: bg,
            foreground: fg,
            active_line: bg.mix(fg, 0.06),
            line_number: bg.mix(fg, 0.55),
            active_line_number: fg,
            gutter: bg,
            invisible: bg.mix(fg, 0.45),
            caret: Some(fg),
            selection: Some(bg.mix(fg, 0.22)),
        }
    }
}

/// Status colours carried by GPUI `HighlightThemeStyle` (flattened into
/// `style` in JSON, exactly like GPUI).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StatusColors {
    pub error: Color,
    #[serde(rename = "error.background")]
    pub error_background: Color,
    #[serde(rename = "error.border")]
    pub error_border: Color,
    pub warning: Color,
    #[serde(rename = "warning.background")]
    pub warning_background: Color,
    #[serde(rename = "warning.border")]
    pub warning_border: Color,
    pub info: Color,
    #[serde(rename = "info.background")]
    pub info_background: Color,
    #[serde(rename = "info.border")]
    pub info_border: Color,
    pub success: Color,
    #[serde(rename = "success.background")]
    pub success_background: Color,
    #[serde(rename = "success.border")]
    pub success_border: Color,
    pub hint: Color,
    #[serde(rename = "hint.background")]
    pub hint_background: Color,
    #[serde(rename = "hint.border")]
    pub hint_border: Color,
    pub created: Color,
    pub modified: Color,
    pub deleted: Color,
}

impl Default for StatusColors {
    fn default() -> Self {
        let bg = Color::rgb(0x1e, 0x1e, 0x1e);
        let error = Color::rgb(0xf4, 0x71, 0x71);
        let warning = Color::rgb(0xe5, 0xc0, 0x7b);
        let info = Color::rgb(0x61, 0xaf, 0xef);
        let success = Color::rgb(0x98, 0xc3, 0x79);
        let hint = info.mix(success, 0.25);
        let with_bg = |fg: Color| (bg.mix(fg, 0.18), fg.mix(bg, 0.35));
        let (error_background, error_border) = with_bg(error);
        let (warning_background, warning_border) = with_bg(warning);
        let (info_background, info_border) = with_bg(info);
        let (success_background, success_border) = with_bg(success);
        let (hint_background, hint_border) = with_bg(hint);
        Self {
            error,
            error_background,
            error_border,
            warning,
            warning_background,
            warning_border,
            info,
            info_background,
            info_border,
            success,
            success_background,
            success_border,
            hint,
            hint_background,
            hint_border,
            created: success,
            modified: warning,
            deleted: error,
        }
    }
}

impl StatusColors {
    /// Build a consistent status group from five foregrounds over `background`.
    pub fn from_foregrounds(
        background: Color,
        error: Color,
        warning: Color,
        info: Color,
        success: Color,
        hint: Color,
    ) -> Self {
        let group = |fg: Color| (background.mix(fg, 0.18), fg.mix(background, 0.35));
        let (error_background, error_border) = group(error);
        let (warning_background, warning_border) = group(warning);
        let (info_background, info_border) = group(info);
        let (success_background, success_border) = group(success);
        let (hint_background, hint_border) = group(hint);
        Self {
            error,
            error_background,
            error_border,
            warning,
            warning_background,
            warning_border,
            info,
            info_background,
            info_border,
            success,
            success_background,
            success_border,
            hint,
            hint_background,
            hint_border,
            created: success,
            modified: warning,
            deleted: error,
        }
    }
}

/// The canonical syntax/editor/status palette.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SyntaxPalette {
    pub editor: EditorColors,
    pub status: StatusColors,
    pub syntax: SyntaxColors,
}

impl Default for SyntaxPalette {
    fn default() -> Self {
        let editor = EditorColors::default();
        let status = StatusColors::default();
        let mut syntax = SyntaxColors::monochrome(editor.foreground);
        syntax.emphasis = RoleStyle::italic(editor.foreground);
        syntax.emphasis_strong = RoleStyle::bold(editor.foreground);
        Self {
            editor,
            status,
            syntax,
        }
    }
}

impl SyntaxPalette {
    pub fn get(&self, role: SyntaxRole) -> &RoleStyle {
        self.syntax.get(role)
    }

    pub fn get_mut(&mut self, role: SyntaxRole) -> &mut RoleStyle {
        self.syntax.get_mut(role)
    }

    pub fn set(&mut self, role: SyntaxRole, style: RoleStyle) {
        self.syntax.set(role, style);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_hex_round_trips() {
        for color in [
            Color::rgb(0x12, 0x34, 0x56),
            Color::new(0xab, 0xcd, 0xef, 0x80),
            Color::rgb(0, 0, 0),
            Color::rgb(255, 255, 255),
        ] {
            let text = color.hex();
            assert_eq!(Color::parse_hex(&text), Some(color), "{text}");
        }
        assert_eq!(Color::parse_hex("#fff"), Some(Color::rgb(255, 255, 255)));
        assert_eq!(Color::parse_hex("#1234"), Some(Color::new(0x11, 0x22, 0x33, 0x44)));
        assert_eq!(Color::parse_hex("nope"), None);
    }

    #[test]
    fn all_41_roles_are_exposed() {
        assert_eq!(SyntaxRole::ALL.len(), 41);
        let palette = SyntaxPalette::default();
        let mut seen = std::collections::BTreeSet::new();
        for role in SyntaxRole::ALL {
            assert!(seen.insert(role.key()), "duplicate key {}", role.key());
            assert_eq!(SyntaxRole::from_key(role.key()), Some(role));
            let _ = palette.get(role);
        }
        assert_eq!(seen.len(), 41);
    }

    #[test]
    fn dotted_keys_serialize_as_gpui_names() {
        let json = serde_json::to_value(SyntaxColors::default()).unwrap();
        for key in [
            "comment.doc",
            "emphasis.strong",
            "punctuation.bracket",
            "punctuation.delimiter",
            "punctuation.list_marker",
            "punctuation.special",
            "link_text",
            "link_uri",
            "string.escape",
            "string.regex",
            "string.special",
            "string.special.symbol",
            "tag.doctype",
            "text.code.span",
            "text.literal",
            "variable.special",
            "type",
            "enum",
        ] {
            assert!(json.get(key).is_some(), "missing key {key}");
        }
        assert!(json.get("comment_doc").is_none());
        assert!(json.get("type_").is_none());
    }
}

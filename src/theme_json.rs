//! Theme files in and out: Lace's own form and gpui-kit's `ThemeSet`.
//!
//! Two shapes go in, one shape comes out:
//!
//! - **Lace's own form** — a theme name and/or the seeds (`base`, `accent`,
//!   `text`, `surface`, `border`, …) plus the spec knobs (radii, widths, the
//!   indicator position). This is the form [`spec_json`] writes and the form
//!   `skin::theme_set_json()` ships the curated presets in, so an exported
//!   theme imports back to the same [`ThemeSpec`].
//! - **gpui-kit's form** — a `ThemeConfig` or a `ThemeSet` (`{"themes":[…]}`),
//!   the shape gpui-component's `ThemeRegistry` reads. Its colour roles are
//!   mapped back onto Lace's seeds and tokens as far as they correspond.
//!
//! Why the import is here rather than in the engine: [`crate::engine`] stays
//! dependency-free, and this module is the only place that needs a parser.
//! Errors are values, never panics — a theme file comes from outside the
//! program.
//!
//! One deliberate asymmetry: a colour Lace's own form names must parse, or
//! the import fails, because the file is claiming that exact value. A
//! gpui-kit colour that has no single seed (its gradients) is skipped, and
//! the role falls back to Lace's derivation.

use serde_json::{Map, Value};

use crate::color::{self, Rgba};
use crate::engine::{
    Contrast, Depth, HoverMode, Rel, Scrollbar, Selection, SideTabFlat, TabIndicator, ThemeSpec,
    TitleMode,
};

use gpui_kit::component::theme::ThemeConfig;

/// What a theme file got wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeJsonError {
    /// Not JSON at all.
    Syntax(String),
    /// JSON, but not a theme.
    Shape(String),
    /// A field holds something the theme cannot use.
    Value {
        field: String,
        value: String,
        why: &'static str,
    },
    /// A theme set without a single theme in it.
    Empty,
}

impl std::fmt::Display for ThemeJsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Syntax(message) => write!(f, "not JSON: {message}"),
            Self::Shape(message) => write!(f, "not a theme: {message}"),
            Self::Value { field, value, why } => write!(f, "`{field}` = {value}: {why}"),
            Self::Empty => write!(f, "the theme set holds no themes"),
        }
    }
}

impl std::error::Error for ThemeJsonError {}

fn value_error(map: &Map<String, Value>, field: &str, why: &'static str) -> ThemeJsonError {
    ThemeJsonError::Value {
        field: field.to_owned(),
        value: map
            .get(field)
            .map(|v| v.to_string())
            .unwrap_or_else(|| "null".into()),
        why,
    }
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// Parse every theme in `text`: a single theme, an array of them, or a set
/// (`{"themes":[…]}`) in either form.
pub fn parse(text: &str) -> Result<Vec<ThemeSpec>, ThemeJsonError> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| ThemeJsonError::Syntax(e.to_string()))?;
    let themes = match value {
        Value::Array(items) => items,
        Value::Object(mut map) => match map.remove("themes") {
            Some(Value::Array(items)) => items,
            Some(other) => {
                return Err(ThemeJsonError::Shape(format!(
                    "`themes` is {}, not an array",
                    kind_of(&other)
                )))
            }
            None => vec![Value::Object(map)],
        },
        other => {
            return Err(ThemeJsonError::Shape(format!(
                "expected a theme object, found {}",
                kind_of(&other)
            )))
        }
    };
    if themes.is_empty() {
        return Err(ThemeJsonError::Empty);
    }
    themes.iter().map(spec_from_value).collect()
}

/// Parse the first theme in `text`.
pub fn parse_one(text: &str) -> Result<ThemeSpec, ThemeJsonError> {
    parse(text)?.into_iter().next().ok_or(ThemeJsonError::Empty)
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

fn spec_from_value(value: &Value) -> Result<ThemeSpec, ThemeJsonError> {
    let Value::Object(map) = value else {
        return Err(ThemeJsonError::Shape(format!(
            "expected a theme object, found {}",
            kind_of(value)
        )));
    };
    if is_kit_config(map) {
        spec_from_kit(map, value)
    } else {
        spec_from_lace(map)
    }
}

/// A gpui-kit `ThemeConfig` always carries `colors`, and its `mode` is the
/// only way it says light or dark; Lace's own form has neither key.
fn is_kit_config(map: &Map<String, Value>) -> bool {
    matches!(map.get("colors"), Some(Value::Object(_)))
        || matches!(map.get("mode"), Some(Value::String(_)))
}

// ---------------------------------------------------------------------------
// Lace's own form
// ---------------------------------------------------------------------------

/// Keys that name the theme this one starts from. The seed key `base` is a
/// colour, so the parent needs a name of its own.
const EXTENDS_KEYS: [&str; 3] = ["extends", "from", "base_theme"];

fn spec_from_lace(map: &Map<String, Value>) -> Result<ThemeSpec, ThemeJsonError> {
    let mut spec = match EXTENDS_KEYS.iter().find_map(|key| map.get(*key)) {
        Some(Value::String(name)) => *crate::themes::by_name(name)
            .ok_or_else(|| value_error(map, "extends", "not a curated theme name"))?,
        Some(other) => {
            return Err(ThemeJsonError::Value {
                field: "extends".into(),
                value: other.to_string(),
                why: "not a theme name",
            })
        }
        None => ThemeSpec::DEFAULT,
    };
    // The name is the one thing an imported theme cannot borrow from `map`
    // for long enough: `ThemeSpec::name` is `&'static str` so presets can be
    // consts, so an imported name is leaked. One small, permanent allocation
    // per theme file the host reads is the price of that const-ness.
    spec.name = leak(opt_str(map, "name")?.unwrap_or("imported").to_owned());

    if let Some(c) = opt_colour(map, "base")? {
        spec.base = c;
    }
    if let Some(c) = opt_colour(map, "accent")? {
        spec.accent = c;
    }
    if let Some(c) = opt_colour(map, "text")? {
        spec.text = c;
    }
    spec.surface = opt_colour(map, "surface")?.or(spec.surface);
    spec.border = opt_colour(map, "border")?.or(spec.border);
    spec.focus_border = opt_colour(map, "focus_border")?.or(spec.focus_border);
    spec.sidebar_tab_border =
        opt_colour(map, "sidebar_tab_border")?.or(spec.sidebar_tab_border);
    spec.sidebar_tab_border_active =
        opt_colour(map, "sidebar_tab_border_active")?.or(spec.sidebar_tab_border_active);
    spec.sidebar_tab_border_hover =
        opt_colour(map, "sidebar_tab_border_hover")?.or(spec.sidebar_tab_border_hover);
    spec.title_bg = opt_colour(map, "title_bg")?.or(spec.title_bg);
    spec.tooltip_bg = opt_colour(map, "tooltip_bg")?.or(spec.tooltip_bg);
    spec.tooltip_text = opt_colour(map, "tooltip_text")?.or(spec.tooltip_text);
    spec.success = opt_colour(map, "success")?.or(spec.success);
    spec.warning = opt_colour(map, "warning")?.or(spec.warning);
    spec.error = opt_colour(map, "error")?.or(spec.error);
    spec.info = opt_colour(map, "info")?.or(spec.info);
    spec.title_rule_focus = opt_colour(map, "title_rule_focus")?.or(spec.title_rule_focus);
    spec.tab_outline_color = opt_colour(map, "tab_outline_color")?.or(spec.tab_outline_color);
    spec.tab_outline_active = opt_colour(map, "tab_outline_active")?.or(spec.tab_outline_active);
    spec.tab_outline_unfocused =
        opt_colour(map, "tab_outline_unfocused")?.or(spec.tab_outline_unfocused);

    // `light_mode` is exact; `is_light` is the one-key boolean the preset
    // export has always written, kept so older readers still find it.
    if let Some(mode) = opt_str(map, "light_mode")? {
        spec.is_light = match mode {
            "auto" => Rel::Auto,
            "light" => Rel::Light,
            "dark" => Rel::Dark,
            _ => return Err(value_error(map, "light_mode", "not auto, light or dark")),
        };
    } else if let Some(light) = opt_bool(map, "is_light")? {
        spec.is_light = if light { Rel::Light } else { Rel::Dark };
    }
    if let Some(v) = opt_str(map, "contrast")? {
        spec.contrast = match v {
            "low" => Contrast::Low,
            "normal" => Contrast::Normal,
            "high" => Contrast::High,
            _ => return Err(value_error(map, "contrast", "not low, normal or high")),
        };
    }
    if let Some(v) = opt_str(map, "depth")? {
        spec.depth = match v {
            "flat" => Depth::Flat,
            "subtle" => Depth::Subtle,
            "raised" => Depth::Raised,
            _ => return Err(value_error(map, "depth", "not flat, subtle or raised")),
        };
    }
    if let Some(v) = opt_str(map, "selection")? {
        spec.selection = match v {
            "solid" => Selection::Solid,
            "tint" => Selection::Tint,
            _ => return Err(value_error(map, "selection", "not solid or tint")),
        };
    }
    if let Some(v) = opt_str(map, "scrollbar")? {
        spec.scrollbar = match v {
            "thin" => Scrollbar::Thin,
            "expanding" => Scrollbar::Expanding,
            "fusion" => Scrollbar::Fusion,
            _ => return Err(value_error(map, "scrollbar", "not thin, expanding or fusion")),
        };
    }
    if let Some(v) = opt_str(map, "title_mode")? {
        spec.title_mode = match v {
            "darker" => TitleMode::Darker,
            "lighter" => TitleMode::Lighter,
            _ => return Err(value_error(map, "title_mode", "not darker or lighter")),
        };
    }
    if let Some(v) = opt_str(map, "hover_mode")? {
        spec.hover_mode = match v {
            "darker" => HoverMode::Darker,
            "lighter" => HoverMode::Lighter,
            _ => return Err(value_error(map, "hover_mode", "not darker or lighter")),
        };
    }
    if let Some(v) = opt_str(map, "tab_indicator")? {
        spec.tab_indicator = match v {
            "none" => TabIndicator::None,
            "top" => TabIndicator::Top,
            "bottom" => TabIndicator::Bottom,
            _ => return Err(value_error(map, "tab_indicator", "not none, top or bottom")),
        };
    }
    if let Some(v) = opt_str(map, "sidebar_tab_flat")? {
        spec.sidebar_tab_flat = match v {
            "all" => SideTabFlat::All,
            "none" => SideTabFlat::None,
            "outward" => SideTabFlat::Outward,
            "inward" => SideTabFlat::Inward,
            _ => return Err(value_error(
                map,
                "sidebar_tab_flat",
                "not all, none, outward or inward",
            )),
        };
    }
    if let Some(v) = opt_bool(map, "keep_tint")? {
        spec.keep_tint = v;
    }
    if let Some(v) = opt_bool(map, "tab_dimming")? {
        spec.tab_dimming = v;
    }
    if let Some(v) = opt_bool(map, "border_below_title")? {
        spec.border_below_title = v;
    }
    if let Some(v) = opt_f64(map, "control_radius")? {
        spec.control_radius = v;
    }
    if let Some(value) = map.get("button_radius") {
        spec.button_radius = match value {
            Value::Null => None,
            Value::Number(n) => Some(n.as_f64().unwrap_or_default()),
            _ => return Err(value_error(map, "button_radius", "not a number")),
        };
    }
    if let Some(value) = map.get("frame_radius") {
        spec.frame_radius = match value {
            Value::Null => None,
            Value::Number(n) => Some(n.as_f64().unwrap_or_default()),
            _ => return Err(value_error(map, "frame_radius", "not a number")),
        };
    }
    if let Some(v) = opt_f64(map, "corner_radius")? {
        spec.corner_radius = v;
    }
    if let Some(v) = opt_f64(map, "tab_radius")? {
        spec.tab_radius = v;
    }
    if let Some(v) = opt_f64(map, "border_width")? {
        spec.border_width = v;
    }
    if let Some(v) = opt_f64(map, "outline_strength")? {
        spec.outline_strength = v;
    }
    if let Some(v) = opt_f64(map, "focus_width")? {
        spec.focus_width = v;
    }
    if let Some(v) = opt_f64(map, "title_height")? {
        spec.title_height = v;
    }
    if let Some(v) = opt_f64(map, "title_rule")? {
        spec.title_rule = v;
    }
    if let Some(v) = opt_f64(map, "tab_outline")? {
        spec.tab_outline = v;
    }
    if let Some(v) = opt_f64(map, "tab_indicator_width")? {
        spec.tab_indicator_width = v;
    }
    if let Some(v) = opt_f64(map, "sidebar_tab_outline")? {
        spec.sidebar_tab_outline = v;
    }
    Ok(spec)
}

/// A theme's name outlives the file it came from, for as long as the app
/// lives. See the note where [`spec_from_lace`] sets it.
fn leak(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

// ---------------------------------------------------------------------------
// gpui-kit's form
// ---------------------------------------------------------------------------

/// Map a gpui-kit `ThemeConfig` onto a [`ThemeSpec`], as far as the two
/// vocabularies line up: the canvas, accent, text and panel seeds come from
/// `background`, `primary`, `foreground` and `list`/`secondary`; the edges
/// from `border`; the title strip from `tab_bar`; the tooltip from
/// `popover`; the status colours from their own roles. Everything else Lace
/// derives, which is the point of the five-seed model.
fn spec_from_kit(map: &Map<String, Value>, value: &Value) -> Result<ThemeSpec, ThemeJsonError> {
    let config: ThemeConfig = match serde_json::from_value(value.clone()) {
        Ok(config) => config,
        Err(e) => {
            return Err(ThemeJsonError::Value {
                field: "theme".into(),
                value: format!("{} ({e})", config_name(map)),
                why: "not a gpui-kit theme config",
            })
        }
    };
    let colours = &config.colors;
    let mut spec = ThemeSpec::DEFAULT;
    spec.name = leak(if config.name.is_empty() {
        "imported".to_owned()
    } else {
        config.name.to_string()
    });

    // The seeds. `primary` is the accent of a gpui-kit theme; `accent` there
    // is only a hover wash, so it is the second choice, not the first.
    if let Some(c) = kit_colour(colours.background.as_deref()) {
        spec.base = c;
    }
    if let Some(c) = kit_colour(colours.primary.as_deref())
        .or_else(|| kit_colour(colours.accent.as_deref()))
    {
        spec.accent = c;
    }
    if let Some(c) = kit_colour(colours.foreground.as_deref()) {
        spec.text = c;
    }
    spec.surface = kit_colour(colours.list.as_deref())
        .or_else(|| kit_colour(colours.secondary.as_deref()));
    spec.border = kit_colour(colours.border.as_deref());
    spec.title_bg = kit_colour(colours.tab_bar.as_deref())
        .or_else(|| kit_colour(colours.title_bar.as_deref()));
    spec.tooltip_bg = kit_colour(colours.popover.as_deref());
    spec.tooltip_text = kit_colour(colours.popover_foreground.as_deref());
    spec.focus_border = kit_colour(colours.ring.as_deref());
    spec.error = kit_colour(colours.danger.as_deref());
    spec.warning = kit_colour(colours.warning.as_deref());
    spec.success = kit_colour(colours.success.as_deref());
    spec.info = kit_colour(colours.info.as_deref());
    if config.mode.is_dark() {
        spec.is_light = Rel::Dark;
    } else {
        spec.is_light = Rel::Light;
    }
    if let Some(radius) = config.radius {
        spec.control_radius = radius as f64;
        spec.tab_radius = radius as f64;
    }
    if let Some(radius) = config.radius_lg {
        spec.corner_radius = radius as f64;
    }
    Ok(spec)
}

fn config_name(map: &Map<String, Value>) -> String {
    map.get("name").map(|v| v.to_string()).unwrap_or_default()
}

/// One gpui-kit colour, or `None` when the theme leaves it out or names
/// something with no single colour in it (a gradient).
fn kit_colour(value: Option<&str>) -> Option<Rgba> {
    let value = value?;
    let hsla = gpui_kit::component::try_parse_color(value).ok()?;
    let rgba: gpui_kit::gpui::Rgba = hsla.into();
    Some([
        (rgba.r * 255.0).round().clamp(0.0, 255.0) as u8,
        (rgba.g * 255.0).round().clamp(0.0, 255.0) as u8,
        (rgba.b * 255.0).round().clamp(0.0, 255.0) as u8,
        (rgba.a * 255.0).round().clamp(0.0, 255.0) as u8,
    ])
}

// ---------------------------------------------------------------------------
// Field readers
// ---------------------------------------------------------------------------

fn opt_colour(map: &Map<String, Value>, field: &str) -> Result<Option<Rgba>, ThemeJsonError> {
    match map.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => parse_colour(s)
            .map(Some)
            .ok_or_else(|| value_error(map, field, "not a colour")),
        Some(_) => Err(value_error(map, field, "not a colour")),
    }
}

/// `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, with or without the `#` (or
/// `0x`), so hand-written theme files need not be exact.
pub(crate) fn parse_colour(text: &str) -> Option<Rgba> {
    let trimmed = text.trim();
    let digits = trimmed
        .strip_prefix('#')
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if !matches!(digits.len(), 3 | 4 | 6 | 8) || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(color::hex(trimmed))
}

fn opt_str<'a>(
    map: &'a Map<String, Value>,
    field: &str,
) -> Result<Option<&'a str>, ThemeJsonError> {
    match map.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(value_error(map, field, "not a string")),
    }
}

fn opt_bool(map: &Map<String, Value>, field: &str) -> Result<Option<bool>, ThemeJsonError> {
    match map.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(value_error(map, field, "not true or false")),
    }
}

fn opt_f64(map: &Map<String, Value>, field: &str) -> Result<Option<f64>, ThemeJsonError> {
    match map.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_f64()
            .map(Some)
            .ok_or_else(|| value_error(map, field, "not a number")),
        Some(_) => Err(value_error(map, field, "not a number")),
    }
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// Writes one JSON object's fields in a fixed order.
struct Writer {
    fields: Vec<String>,
}

impl Writer {
    fn new() -> Self {
        Self {
            fields: Vec::with_capacity(48),
        }
    }

    fn put(&mut self, key: &str, value: String) {
        self.fields.push(format!("\"{key}\":{value}"));
    }

    /// A colour key, written as hex or as `null` when the theme leaves it
    /// underived.
    fn colour(&mut self, key: &str, value: Option<Rgba>) {
        let text = match value {
        Some(c) => format!("\"{}\"", color::hex_str(c)),
        None => "null".to_owned(),
        };
        self.put(key, text);
    }

    fn enum_value(&mut self, key: &str, value: &str) {
        self.put(key, format!("\"{value}\""));
    }

    fn finish(self) -> String {
        format!("{{{}}}", self.fields.join(","))
    }
}

/// One theme as JSON, in Lace's own form. Every field of the spec is
/// written, so [`parse_one`] gives back the same [`ThemeSpec`] — a lossy
/// export would make an export/import round trip quietly rewrite the theme it
/// started from.
pub fn spec_json(spec: &ThemeSpec) -> String {
    let mut out = Writer::new();

    out.put("name", format!("\"{}\"", spec.name));
    out.put("base", format!("\"{}\"", color::hex_str(spec.base)));
    out.put("accent", format!("\"{}\"", color::hex_str(spec.accent)));
    out.put("text", format!("\"{}\"", color::hex_str(spec.text)));
    out.colour("surface", spec.surface);
    out.colour("border", spec.border);
    out.colour("focus_border", spec.focus_border);
    out.colour("sidebar_tab_border", spec.sidebar_tab_border);
    out.colour("sidebar_tab_border_active", spec.sidebar_tab_border_active);
    out.colour("sidebar_tab_border_hover", spec.sidebar_tab_border_hover);
    out.colour("title_bg", spec.title_bg);
    out.colour("tooltip_bg", spec.tooltip_bg);
    out.colour("tooltip_text", spec.tooltip_text);
    out.colour("success", spec.success);
    out.colour("warning", spec.warning);
    out.colour("error", spec.error);
    out.colour("info", spec.info);
    // `is_light` is the boolean the preset export has always written, so an
    // external reader keeps finding it; `light_mode` is the exact knob, which
    // a boolean cannot express (auto and dark both read as `false`).
    out.put(
        "is_light",
        (spec.is_light == Rel::Light).to_string(),
    );
    out.put(
        "light_mode",
        format!(
            "\"{}\"",
            match spec.is_light {
                Rel::Auto => "auto",
                Rel::Light => "light",
                Rel::Dark => "dark",
            }
        ),
    );
    out.enum_value("contrast", spec.contrast.as_str());
    out.enum_value("depth", spec.depth.as_str());
    let selection = match spec.selection {
        Selection::Solid => "solid",
        Selection::Tint => "tint",
    };
    out.enum_value("selection", selection);
    let scrollbar = match spec.scrollbar {
        Scrollbar::Thin => "thin",
        Scrollbar::Expanding => "expanding",
        Scrollbar::Fusion => "fusion",
    };
    out.enum_value("scrollbar", scrollbar);
    let title_mode = match spec.title_mode {
        TitleMode::Darker => "darker",
        TitleMode::Lighter => "lighter",
    };
    out.enum_value("title_mode", title_mode);
    let hover_mode = match spec.hover_mode {
        HoverMode::Darker => "darker",
        HoverMode::Lighter => "lighter",
    };
    out.enum_value("hover_mode", hover_mode);
    out.put("keep_tint", spec.keep_tint.to_string());
    out.put("control_radius", number(spec.control_radius));
    out.put("button_radius", option_number(spec.button_radius));
    out.put("frame_radius", option_number(spec.frame_radius));
    out.put("corner_radius", number(spec.corner_radius));
    out.put("tab_radius", number(spec.tab_radius));
    out.put("border_width", number(spec.border_width));
    out.put("outline_strength", number(spec.outline_strength));
    out.put("focus_width", number(spec.focus_width));
    out.put("title_height", number(spec.title_height));
    out.put("title_rule", number(spec.title_rule));
    out.colour("title_rule_focus", spec.title_rule_focus);
    out.put("tab_outline", number(spec.tab_outline));
    out.colour("tab_outline_color", spec.tab_outline_color);
    out.colour("tab_outline_active", spec.tab_outline_active);
    let tab_indicator = match spec.tab_indicator {
        TabIndicator::None => "none",
        TabIndicator::Top => "top",
        TabIndicator::Bottom => "bottom",
    };
    out.enum_value("tab_indicator", tab_indicator);
    out.put("tab_indicator_width", number(spec.tab_indicator_width));
    out.put("tab_dimming", spec.tab_dimming.to_string());
    out.put("border_below_title", spec.border_below_title.to_string());
    out.colour("tab_outline_unfocused", spec.tab_outline_unfocused);
    out.put("sidebar_tab_outline", number(spec.sidebar_tab_outline));
    let sidebar_tab_flat = match spec.sidebar_tab_flat {
        SideTabFlat::All => "all",
        SideTabFlat::None => "none",
        SideTabFlat::Outward => "outward",
        SideTabFlat::Inward => "inward",
    };
    out.enum_value("sidebar_tab_flat", sidebar_tab_flat);
    out.finish()
}

/// A whole theme set, the shape `ThemeRegistry::load_themes_from_str` and
/// Lace's own tools read.
pub fn theme_set_json(themes: &[&ThemeSpec]) -> String {
    let body = themes
        .iter()
        .map(|spec| spec_json(spec))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"version\":\"{}\",\"themes\":[{body}]}}",
        crate::LACE_VERSION
    )
}

fn number(value: f64) -> String {
    // JSON has no NaN or infinity, and a theme knob is never either.
    if value.is_finite() {
        format!("{value}")
    } else {
        "0".to_owned()
    }
}

fn option_number(value: Option<f64>) -> String {
    match value {
        Some(v) => number(v),
        None => "null".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::build;
    use crate::themes::ALL;

    #[test]
    fn every_preset_survives_the_export_import_round_trip() {
        for spec in ALL {
            let json = spec_json(spec);
            let back = parse_one(&json).unwrap_or_else(|e| panic!("{}: {e}", spec.name));
            assert_eq!(&back, spec, "{} did not round trip", spec.name);
            // The same tokens, not just the same spec.
            assert_eq!(build(&back).fingerprint(), build(spec).fingerprint());
        }
    }

    #[test]
    fn the_whole_set_imports_back_in_order() {
        let json = theme_set_json(&ALL);
        let back = parse(&json).unwrap();
        assert_eq!(back.len(), ALL.len());
        for (spec, imported) in ALL.iter().zip(back.iter()) {
            assert_eq!(spec.name, imported.name);
            assert_eq!(build(spec).fingerprint(), build(imported).fingerprint());
        }
    }

    #[test]
    fn a_lace_theme_can_extend_a_preset() {
        let spec = parse_one(r##"{"extends":"midnight","accent":"#ff9a00","name":"mine"}"##).unwrap();
        assert_eq!(spec.name, "mine");
        assert_eq!(spec.accent, [255, 154, 0, 255]);
        // Everything else is midnight's.
        assert_eq!(spec.base, crate::themes::MIDNIGHT.base);
        assert_eq!(spec.title_rule, crate::themes::MIDNIGHT.title_rule);
    }

    #[test]
    fn a_kit_theme_maps_onto_the_seeds() {
        let json = r##"{
            "name": "Kit",
            "mode": "dark",
            "radius": 6,
            "radius.lg": 10,
            "colors": {
                "background": "#111318",
                "foreground": "#d7dae0",
                "primary.background": "#4f8cff",
                "border": "#2a2f3a",
                "tab_bar.background": "#181c24",
                "popover.background": "#20252f",
                "danger.background": "#ff5555",
                "list.background": "#151922"
            }
        }"##;
        let spec = parse_one(json).unwrap();
        assert_eq!(spec.name, "Kit");
        assert_eq!(spec.base, [0x11, 0x13, 0x18, 255]);
        assert_eq!(spec.accent, [0x4f, 0x8c, 0xff, 255]);
        assert_eq!(spec.text, [0xd7, 0xda, 0xe0, 255]);
        assert_eq!(spec.surface, Some([0x15, 0x19, 0x22, 255]));
        assert_eq!(spec.border, Some([0x2a, 0x2f, 0x3a, 255]));
        assert_eq!(spec.title_bg, Some([0x18, 0x1c, 0x24, 255]));
        assert_eq!(spec.tooltip_bg, Some([0x20, 0x25, 0x2f, 255]));
        assert_eq!(spec.error, Some([0xff, 0x55, 0x55, 255]));
        assert_eq!(spec.is_light, Rel::Dark);
        assert_eq!(spec.control_radius, 6.);
        assert_eq!(spec.corner_radius, 10.);
    }

    #[test]
    fn a_kit_theme_set_reads_every_theme() {
        let json = r##"{"name":"Set","themes":[
            {"name":"A","mode":"dark","colors":{"background":"#000000"}},
            {"name":"B","mode":"light","colors":{"background":"#ffffff"}}
        ]}"##;
        let specs = parse(json).unwrap();
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].name, "A");
        assert_eq!(specs[1].name, "B");
        assert_eq!(specs[1].is_light, Rel::Light);
    }

    #[test]
    fn errors_are_values() {
        // Not JSON.
        assert!(matches!(parse("nope"), Err(ThemeJsonError::Syntax(_))));
        // JSON, but not a theme.
        assert!(matches!(parse("[1, 2]"), Err(ThemeJsonError::Shape(_))));
        assert!(matches!(
            parse(r#"{"themes":"nope"}"#),
            Err(ThemeJsonError::Shape(_))
        ));
        assert!(matches!(parse(r#"{"themes":[]}"#), Err(ThemeJsonError::Empty)));
        // A colour that is not a colour, and a knob value that is not one.
        match parse(r#"{"name":"x","accent":"not a colour"}"#) {
            Err(ThemeJsonError::Value { field, .. }) => assert_eq!(field, "accent"),
            other => panic!("{other:?}"),
        }
        match parse(r#"{"name":"x","contrast":"extreme"}"#) {
            Err(ThemeJsonError::Value { field, .. }) => assert_eq!(field, "contrast"),
            other => panic!("{other:?}"),
        }
        // An unknown parent theme.
        assert!(matches!(
            parse(r#"{"extends":"no_such_theme"}"#),
            Err(ThemeJsonError::Value { .. })
        ));
    }

    #[test]
    fn colours_parse_in_every_short_form() {
        assert_eq!(parse_colour("#282a36"), Some([40, 42, 54, 255]));
        assert_eq!(parse_colour("282a36"), Some([40, 42, 54, 255]));
        assert_eq!(parse_colour("#fff"), Some([255, 255, 255, 255]));
        assert_eq!(parse_colour("#1e1e2e80"), Some([30, 30, 46, 128]));
        assert_eq!(parse_colour("0xff9a00"), Some([255, 154, 0, 255]));
        assert_eq!(parse_colour("#12345"), None);
        assert_eq!(parse_colour("rgb(1,2,3)"), None);
    }
}

//! The Studio's JSON document and the conversions to and from Lace's types.
//!
//! One file holds everything a session needs:
//!
//! ```json
//! {
//!   "version": 1,
//!   "theme": { ...existing theme JSON, see `lace_gpui::theme_json`... },
//!   "overrides": { "accent": "#ff9a00" },
//!   "style": { "font_scale": 1.0, ... },
//!   "app": { "modern_look": false, "pill_tabs": false, "pill_radius": null, "dock_preset": "flagship", ... }
//! }
//! ```
//!
//! `theme` is the palette-only format `skin::apply_theme_json` reads; the
//! optional sections on the side describe how the app presents it. Loading
//! tolerates missing sections (they take their defaults) and also accepts a
//! plain theme JSON file (palette only, the app/style sections at default).

use std::collections::BTreeMap;
use std::path::PathBuf;

use lace_gpui::color::{self, Rgba};
use lace_gpui::engine::ThemeSpec;
use lace_gpui::overrides::ThemeOverrides;
use lace_gpui::sidebar::SidebarFocus;
use lace_gpui::skin::WidgetStyle;
use lace_widgets::style::LaceStyle;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The document version this build writes.
pub const VERSION: u32 = 1;
/// The palette a Studio document starts from when it names none.
pub const DEFAULT_THEME: &str = "midnight";

/// The LaceStyle knobs a theme's [`ThemeSpec`] does not carry.
///
/// Radii, focus width, outline strength and the scrollbar mode live in the
/// theme spec (`theme` section) and arrive through `LaceStyle::new`; these
/// are the extra LaceStyle fields a user tunes, stored in `style`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleDoc {
    /// Central font scale shared by LaceStyle and gpui-kit's rem.
    pub font_scale: f32,
    /// Height of a one-line control at scale 1, px.
    pub control_height: f32,
    /// Splitter grip length, px.
    pub splitter_length: f32,
    /// Whether fields and views draw their 1 px outline.
    pub field_outline: bool,
    /// Width a scrollbar reserves, px.
    pub scrollbar_width: f32,
    /// Handle thickness of an expanding bar at rest, px.
    pub scrollbar_rest: f32,
    /// Time an expanding bar takes to grow or shrink, ms; 0 snaps.
    pub scrollbar_grow_ms: f32,
    /// Whether item views overlay their scrollbars on the content.
    pub scrollbar_overlay: bool,
    /// Opacity multiplier for every shadow.
    pub shadow_strength: f32,
    /// Blur radius multiplier for every shadow.
    pub shadow_blur: f32,
    /// Extra opacity multiplier for the popup panel shadow.
    pub popup_shadow: f32,
}

impl Default for StyleDoc {
    fn default() -> Self {
        Self {
            font_scale: 1.0,
            control_height: 24.0,
            splitter_length: 50.0,
            field_outline: true,
            scrollbar_width: 14.0,
            scrollbar_rest: 4.0,
            scrollbar_grow_ms: 300.0,
            scrollbar_overlay: true,
            shadow_strength: 1.0,
            shadow_blur: 1.0,
            popup_shadow: 1.0,
        }
    }
}

impl StyleDoc {
    /// Write these knobs onto a freshly built [`LaceStyle`].
    ///
    /// `font_scale` is applied by `lace_widgets::set_font_scale` before
    /// `install`, which scales the style; `install` owns `font_size`,
    /// `small_font_size` and `font_scale` itself.
    pub fn apply_to(&self, style: &mut LaceStyle) {
        style.control_height = self.control_height.max(12.0);
        style.splitter_length = self.splitter_length.max(0.0);
        style.field_outline = self.field_outline;
        style.scrollbar_width = self.scrollbar_width.max(4.0);
        style.scrollbar_rest = self.scrollbar_rest.max(1.0);
        style.scrollbar_grow_ms = self.scrollbar_grow_ms.max(0.0);
        style.scrollbar_overlay = self.scrollbar_overlay;
        style.shadow_strength = self.shadow_strength.max(0.0);
        style.shadow_blur = self.shadow_blur.max(0.0);
        style.popup_shadow = self.popup_shadow.max(0.0);
    }
}

/// The dock geometry presets the workbench offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockPreset {
    /// Gapped, outlined cards with the theme's large radius.
    #[default]
    Flagship,
    /// Square panels with a tighter gap.
    Minimal,
    /// gpui-kit's stock geometry.
    Stock,
}

impl DockPreset {
    pub const ALL: [Self; 3] = [Self::Flagship, Self::Minimal, Self::Stock];

    pub fn label(self) -> &'static str {
        match self {
            Self::Flagship => "Flagship",
            Self::Minimal => "Minimal",
            Self::Stock => "Stock",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Flagship => 0,
            Self::Minimal => 1,
            Self::Stock => 2,
        }
    }
}

/// [`SidebarFocus`] with serde names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarFocusDoc {
    #[default]
    TakeAndRestore,
    TakeOnly,
    NoTransfer,
}

impl From<SidebarFocusDoc> for SidebarFocus {
    fn from(value: SidebarFocusDoc) -> Self {
        match value {
            SidebarFocusDoc::TakeAndRestore => SidebarFocus::TakeAndRestore,
            SidebarFocusDoc::TakeOnly => SidebarFocus::TakeOnly,
            SidebarFocusDoc::NoTransfer => SidebarFocus::NoTransfer,
        }
    }
}

impl From<SidebarFocus> for SidebarFocusDoc {
    fn from(value: SidebarFocus) -> Self {
        match value {
            SidebarFocus::TakeAndRestore => SidebarFocusDoc::TakeAndRestore,
            SidebarFocus::TakeOnly => SidebarFocusDoc::TakeOnly,
            SidebarFocus::NoTransfer => SidebarFocusDoc::NoTransfer,
        }
    }
}

/// [`WidgetStyle`] with serde names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetStyleDoc {
    /// The palette over gpui-kit's stock widgets.
    #[default]
    Theme,
    /// The palette plus Lace's BaseStyle on gpui-kit's stock widgets.
    LaceBase,
}

impl From<WidgetStyleDoc> for WidgetStyle {
    fn from(value: WidgetStyleDoc) -> Self {
        match value {
            WidgetStyleDoc::Theme => WidgetStyle::Theme,
            WidgetStyleDoc::LaceBase => WidgetStyle::LaceBase,
        }
    }
}

/// Numbers that override the chosen [`DockPreset`]; `None` follows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockGeometryDoc {
    /// Gap between panels and dock regions, px.
    pub gap: Option<f32>,
    /// Inset around the whole dock area, px.
    pub gap_outer: Option<f32>,
    /// Corner radius of a panel box, px.
    pub panel_radius: Option<f32>,
}

/// App-side profile settings: how the host presents the theme.
///
/// These are deliberately *not* part of the palette theme JSON: another host
/// may choose to ignore or replace them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppDoc {
    /// Lace's optional modern look (`skin::set_modern_look`).
    pub modern_look: bool,
    /// Pill tabs and sidebar rail buttons (`skin::set_pill_tabs`,
    /// `LaceStyle::pill_tabs`). Independent of the modern look.
    pub pill_tabs: bool,
    /// Optional pill corner radius in px (`skin::set_pill_radius`,
    /// `LaceStyle::pill_radius`); unticked / null follows the theme default.
    pub pill_radius: Option<f32>,
    /// gpui-kit stock widgets: plain Theme or LaceBase.
    pub widget_style: WidgetStyleDoc,
    /// Dock geometry preset (`Flagship` / `Minimal` / `Stock`).
    pub dock_preset: DockPreset,
    /// Individual dock geometry numbers, when they override the preset.
    pub dock: DockGeometryDoc,
    /// What a sidebar does with keyboard focus (`SidebarFocus`).
    pub sidebar_focus: SidebarFocusDoc,
}

impl Default for AppDoc {
    fn default() -> Self {
        Self {
            modern_look: false,
            pill_tabs: false,
            pill_radius: None,
            widget_style: WidgetStyleDoc::Theme,
            dock_preset: DockPreset::Flagship,
            dock: DockGeometryDoc::default(),
            sidebar_focus: SidebarFocusDoc::TakeAndRestore,
        }
    }
}

/// One Studio file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioDoc {
    /// Format version.
    pub version: u32,
    /// The existing theme JSON (spec), as a JSON value.
    pub theme: Value,
    /// Sparse role overrides: `role -> "#rrggbb"`.
    pub overrides: BTreeMap<String, String>,
    /// LaceStyle knobs not carried by the theme spec.
    pub style: StyleDoc,
    /// App profile: modern look, dock geometry, sidebar focus.
    pub app: AppDoc,
}

impl Default for StudioDoc {
    fn default() -> Self {
        Self {
            version: VERSION,
            theme: theme_value(
                lace_gpui::themes::by_name(DEFAULT_THEME).unwrap_or(&ThemeSpec::DEFAULT),
            ),
            overrides: BTreeMap::new(),
            style: StyleDoc::default(),
            app: AppDoc::default(),
        }
    }
}

impl StudioDoc {
    /// Assemble a document from live state.
    pub fn from_state(
        spec: &ThemeSpec,
        overrides: &BTreeMap<String, Rgba>,
        style: StyleDoc,
        app: AppDoc,
    ) -> Self {
        Self {
            version: VERSION,
            theme: theme_value(spec),
            overrides: overrides
                .iter()
                .map(|(role, colour)| (role.clone(), color::hex_str(*colour)))
                .collect(),
            style,
            app,
        }
    }

    /// Pretty JSON for saving.
    pub fn to_pretty_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    /// The palette-only theme JSON, in the existing theme JSON format.
    pub fn palette_json(&self) -> String {
        let text = match serde_json::to_string(&self.theme) {
            Ok(text) => text,
            Err(_) => return "{}".into(),
        };
        match serde_json::from_str::<Value>(&text) {
            Ok(value) => serde_json::to_string_pretty(&value).unwrap_or(text),
            Err(_) => text,
        }
    }

    /// Split into the live state the app edits.
    pub fn into_loaded(self) -> Result<LoadedTheme, String> {
        let mut notes = Vec::new();
        if self.version != VERSION {
            notes.push(format!(
                "document version {} (this build writes {VERSION})",
                self.version
            ));
        }
        let spec = if self.theme.is_null() {
            lace_gpui::themes::by_name(DEFAULT_THEME)
                .copied()
                .unwrap_or(ThemeSpec::DEFAULT)
        } else {
            let text = serde_json::to_string(&self.theme)
                .map_err(|error| format!("theme section: {error}"))?;
            lace_gpui::theme_json::parse_one(&text)
                .map_err(|error| format!("theme section: {error}"))?
        };
        let mut overrides = BTreeMap::new();
        for (role, text) in self.overrides {
            match parse_hex(&text) {
                Some(colour) => {
                    overrides.insert(role, colour);
                }
                None => notes.push(format!("ignored override `{role}`: `{text}` is not a colour")),
            }
        }
        Ok(LoadedTheme {
            spec,
            overrides,
            style: self.style,
            app: self.app,
            notes,
        })
    }
}

/// Where the Studio keeps its autosaved session and dialog hints.
pub fn config_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        PathBuf::from(appdata).join("Lace").join("ThemeStudio")
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home)
            .join(".config")
            .join("lace-theme-studio")
    } else {
        std::env::temp_dir().join("lace-theme-studio")
    }
}

/// The file the last session is autosaved to.
pub fn session_path() -> PathBuf {
    config_dir().join("session.studio.json")
}

/// The live state a [`StudioDoc`] (or plain theme JSON) loads into.
#[derive(Clone, Debug)]
pub struct LoadedTheme {
    pub spec: ThemeSpec,
    pub overrides: BTreeMap<String, Rgba>,
    pub style: StyleDoc,
    pub app: AppDoc,
    /// Non-fatal observations from loading, for the status line.
    pub notes: Vec<String>,
}

/// The theme section's JSON value for `spec`.
pub fn theme_value(spec: &ThemeSpec) -> Value {
    serde_json::from_str(&lace_gpui::theme_json::spec_json(spec)).unwrap_or(Value::Null)
}

/// Parse a hex colour (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `#` optional).
pub fn parse_hex(text: &str) -> Option<Rgba> {
    let trimmed = text.trim();
    let digits = trimmed
        .strip_prefix('#')
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if !matches!(digits.len(), 3 | 4 | 6 | 8)
        || !digits.chars().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    Some(color::hex(trimmed))
}

/// Turn the Studio's role map into a [`ThemeOverrides`], ready for
/// `skin::apply_overrides_styled`.
pub fn theme_overrides(map: &BTreeMap<String, Rgba>) -> Result<ThemeOverrides, String> {
    let mut object = Map::new();
    for (role, colour) in map {
        object.insert(role.clone(), Value::String(color::hex_str(*colour)));
    }
    ThemeOverrides::from_map(&object).map_err(|error| error.to_string())
}

fn is_studio_document(map: &Map<String, Value>) -> bool {
    map.contains_key("theme")
        || map.contains_key("overrides")
        || map.contains_key("style")
        || map.contains_key("app")
        || (map.contains_key("version") && !map.contains_key("themes"))
}

/// Read either a Studio document or a plain theme JSON file.
///
/// A plain theme JSON (one theme or a theme set; the first theme is taken)
/// loads its palette and keeps default overrides, style and app profile.
pub fn load_document(text: &str) -> Result<LoadedTheme, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|error| format!("not valid JSON: {error}"))?;
    let Value::Object(map) = &value else {
        return Err("expected a JSON object".into());
    };
    if is_studio_document(map) {
        let doc: StudioDoc = serde_json::from_value(value)
            .map_err(|error| format!("invalid studio document: {error}"))?;
        doc.into_loaded()
    } else {
        let spec = lace_gpui::theme_json::parse_one(text)
            .map_err(|error| format!("not a theme or studio JSON file: {error}"))?;
        Ok(LoadedTheme {
            spec,
            overrides: BTreeMap::new(),
            style: StyleDoc::default(),
            app: AppDoc::default(),
            notes: vec!["loaded a palette-only theme JSON".into()],
        })
    }
}

// ---------------------------------------------------------------------------
// ThemeSpec colour fields and overridable roles, for the editor
// ---------------------------------------------------------------------------

/// The overridable role names Lace's rule table keeps, with a short gloss.
///
/// These are the canonical names (`src/overrides.rs`'s first name per rule);
/// writing an alias in a file lands on the same token.
pub const OVERRIDABLE_ROLES: &[(&str, &str)] = &[
    ("background", "Canvas background"),
    ("foreground", "Body text"),
    ("muted_foreground", "Muted / secondary text"),
    ("tab_active_foreground", "Active tab / title text"),
    ("accent", "Accent fill and highlight"),
    ("accent_foreground", "Text on the accent"),
    ("border", "Borders and dividers"),
    ("ring", "Focus ring and drag border"),
    ("secondary", "Raised button fill"),
    ("tab_bar", "Title strip and table header"),
    ("tab_active", "Panel body"),
    ("popover", "Popover / tooltip fill"),
    ("popover_foreground", "Popover / tooltip text"),
    ("danger", "Error / danger"),
    ("warning", "Warning"),
    ("success", "Success"),
    ("info", "Information"),
    ("chart_bearish", "Bearish chart series"),
    ("selection", "Selection fill"),
    ("skeleton", "Mid tone: skeleton, slider bar, switch"),
    ("sidebar", "Sidebar rail background"),
    ("list_even", "Zebra row fill"),
];

/// The current colour of a theme spec colour field.
pub fn spec_colour(spec: &ThemeSpec, key: &str) -> Option<Rgba> {
    match key {
        "base" => Some(spec.base),
        "accent" => Some(spec.accent),
        "text" => Some(spec.text),
        "surface" => spec.surface,
        "border" => spec.border,
        "focus_border" => spec.focus_border,
        "sidebar_tab_border" => spec.sidebar_tab_border,
        "sidebar_tab_border_active" => spec.sidebar_tab_border_active,
        "sidebar_tab_border_hover" => spec.sidebar_tab_border_hover,
        "title_bg" => spec.title_bg,
        "tooltip_bg" => spec.tooltip_bg,
        "tooltip_text" => spec.tooltip_text,
        "success" => spec.success,
        "warning" => spec.warning,
        "error" => spec.error,
        "info" => spec.info,
        "title_rule_focus" => spec.title_rule_focus,
        "tab_outline_color" => spec.tab_outline_color,
        "tab_outline_active" => spec.tab_outline_active,
        "tab_outline_unfocused" => spec.tab_outline_unfocused,
        _ => None,
    }
}

/// Set a theme spec colour field. Required fields (`base`, `accent`, `text`)
/// ignore `None`; optional fields become unset.
pub fn set_spec_colour(spec: &mut ThemeSpec, key: &str, colour: Option<Rgba>) {
    match (key, colour) {
        ("base", Some(c)) => spec.base = c,
        ("accent", Some(c)) => spec.accent = c,
        ("text", Some(c)) => spec.text = c,
        ("surface", c) => spec.surface = c,
        ("border", c) => spec.border = c,
        ("focus_border", c) => spec.focus_border = c,
        ("sidebar_tab_border", c) => spec.sidebar_tab_border = c,
        ("sidebar_tab_border_active", c) => spec.sidebar_tab_border_active = c,
        ("sidebar_tab_border_hover", c) => spec.sidebar_tab_border_hover = c,
        ("title_bg", c) => spec.title_bg = c,
        ("tooltip_bg", c) => spec.tooltip_bg = c,
        ("tooltip_text", c) => spec.tooltip_text = c,
        ("success", c) => spec.success = c,
        ("warning", c) => spec.warning = c,
        ("error", c) => spec.error = c,
        ("info", c) => spec.info = c,
        ("title_rule_focus", c) => spec.title_rule_focus = c,
        ("tab_outline_color", c) => spec.tab_outline_color = c,
        ("tab_outline_active", c) => spec.tab_outline_active = c,
        ("tab_outline_unfocused", c) => spec.tab_outline_unfocused = c,
        _ => {}
    }
}

/// A sensible starting colour for a role override, taken from the resolved
/// token the role names.
pub fn role_colour(role: &str, tokens: &lace_gpui::engine::Tokens) -> Rgba {
    match role {
        "background" => tokens.canvas_bg,
        "foreground" => tokens.text,
        "muted_foreground" => tokens.text_muted,
        "tab_active_foreground" => tokens.text_active,
        "accent" => tokens.accent_color,
        "accent_foreground" => tokens.highlighted_text,
        "border" => tokens.border_color,
        "ring" => tokens.focus_border_color,
        "secondary" => tokens.button_bg,
        "tab_bar" => tokens.tab_bg_normal,
        "tab_active" => tokens.panel_bg,
        "popover" => tokens.tooltip_bg,
        "popover_foreground" => tokens.tooltip_text,
        "danger" => tokens.error,
        "warning" => tokens.warning,
        "success" => tokens.success,
        "info" => tokens.info,
        "chart_bearish" => tokens.error,
        "selection" => tokens.highlight,
        "skeleton" => tokens.color_mid,
        "sidebar" => tokens.sidebar_bg,
        "list_even" => tokens.alternate_base,
        _ => tokens.text,
    }
}

/// Every colour field of a theme spec, required and optional.
pub fn copy_colours(from: &ThemeSpec, to: &mut ThemeSpec) {
    for key in ["base", "accent", "text"] {
        set_spec_colour(to, key, spec_colour(from, key));
    }
    for key in [
        "surface",
        "border",
        "focus_border",
        "sidebar_tab_border",
        "sidebar_tab_border_active",
        "sidebar_tab_border_hover",
        "title_bg",
        "tooltip_bg",
        "tooltip_text",
        "success",
        "warning",
        "error",
        "info",
        "title_rule_focus",
        "tab_outline_color",
        "tab_outline_active",
        "tab_outline_unfocused",
    ] {
        set_spec_colour(to, key, spec_colour(from, key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_document_round_trips() {
        let doc = StudioDoc::default();
        let json = doc.to_pretty_json();
        let back = load_document(&json).expect("default document loads");
        assert_eq!(back.spec.name, DEFAULT_THEME);
        assert_eq!(back.spec, *lace_gpui::themes::by_name(DEFAULT_THEME).unwrap());
        assert!(back.overrides.is_empty());
        assert_eq!(back.style, StyleDoc::default());
        assert_eq!(back.app, AppDoc::default());
    }

    #[test]
    fn full_document_round_trips() {
        let spec = *lace_gpui::themes::by_name("violet_haze").unwrap();
        let mut overrides = BTreeMap::new();
        overrides.insert("accent".into(), color::hex("#ff9a00"));
        overrides.insert("background".into(), color::hex("#101014"));
        let style = StyleDoc {
            font_scale: 1.15,
            control_height: 28.0,
            splitter_length: 60.0,
            field_outline: false,
            scrollbar_width: 16.0,
            scrollbar_rest: 5.0,
            scrollbar_grow_ms: 250.0,
            scrollbar_overlay: false,
            shadow_strength: 1.25,
            shadow_blur: 0.8,
            popup_shadow: 1.5,
        };
        let app = AppDoc {
            modern_look: true,
            pill_tabs: true,
            pill_radius: Some(12.0),
            widget_style: WidgetStyleDoc::LaceBase,
            dock_preset: DockPreset::Minimal,
            dock: DockGeometryDoc {
                gap: Some(6.0),
                gap_outer: Some(8.0),
                panel_radius: Some(4.0),
            },
            sidebar_focus: SidebarFocusDoc::TakeOnly,
        };
        let doc = StudioDoc::from_state(&spec, &overrides, style.clone(), app.clone());
        let json = doc.to_pretty_json();
        let back = load_document(&json).expect("studio document loads");
        assert_eq!(back.spec, spec);
        assert_eq!(back.overrides, overrides);
        assert_eq!(back.style, style);
        assert_eq!(back.app, app);
        assert!(back.notes.is_empty());

        // The palette-only export is the existing theme JSON format.
        let palette = doc.palette_json();
        let parsed = lace_gpui::theme_json::parse_one(&palette).expect("palette export parses");
        assert_eq!(parsed, spec);
    }

    #[test]
    fn plain_theme_json_loads() {
        let spec = *lace_gpui::themes::by_name("dracula").unwrap();
        let plain = lace_gpui::theme_json::spec_json(&spec);
        let loaded = load_document(&plain).expect("plain theme loads");
        assert_eq!(loaded.spec, spec);
        assert!(loaded.overrides.is_empty());
        assert_eq!(loaded.style, StyleDoc::default());
        assert_eq!(loaded.app, AppDoc::default());
        assert!(!loaded.notes.is_empty());
    }

    #[test]
    fn missing_sections_use_defaults() {
        let loaded = load_document(r#"{"version":1}"#).expect("minimal document loads");
        assert_eq!(loaded.spec.name, DEFAULT_THEME);
        assert_eq!(loaded.style, StyleDoc::default());
        assert_eq!(loaded.app, AppDoc::default());

        let loaded = load_document(r#"{"app":{"modern_look":true}}"#).expect("app-only loads");
        assert_eq!(loaded.spec.name, DEFAULT_THEME);
        assert!(loaded.app.modern_look);
        assert!(!loaded.app.pill_tabs);
        assert_eq!(loaded.app.pill_radius, None);
        assert_eq!(loaded.app.dock_preset, DockPreset::Flagship);

        let loaded = load_document(
            r#"{"app":{"pill_tabs":true,"pill_radius":null}}"#,
        )
        .expect("pill-only loads");
        assert!(loaded.app.pill_tabs);
        assert_eq!(loaded.app.pill_radius, None);
        let loaded = load_document(
            r#"{"app":{"pill_tabs":true,"pill_radius":14}}"#,
        )
        .expect("pill radius loads");
        assert_eq!(loaded.app.pill_radius, Some(14.0));

        let loaded = load_document(r#"{"style":{"font_scale":1.4}}"#).expect("style-only loads");
        assert_eq!(loaded.style.font_scale, 1.4);
        assert_eq!(loaded.style.control_height, 24.0);
        assert_eq!(loaded.spec.name, DEFAULT_THEME);
    }

    #[test]
    fn invalid_override_is_skipped_with_a_note() {
        let loaded = load_document(
            r##"{"version":1,"overrides":{"accent":"#ff9a00","border":"not-a-colour"}}"##,
        )
        .expect("document still loads");
        assert_eq!(loaded.overrides.len(), 1);
        assert_eq!(loaded.overrides.get("accent"), Some(&color::hex("#ff9a00")));
        assert_eq!(loaded.notes.len(), 1);
    }

    #[test]
    fn overrides_reach_theme_overrides() {
        let mut map = BTreeMap::new();
        map.insert("accent".to_owned(), color::hex("#ff9a00"));
        map.insert("border".to_owned(), color::hex("#3a3a3a"));
        let parsed = theme_overrides(&map).expect("override map parses");
        assert_eq!(
            parsed.roles().collect::<Vec<_>>(),
            vec!["accent", "border"]
        );
        let spec = *lace_gpui::themes::by_name("midnight").unwrap();
        let (_, tokens, report) = lace_gpui::overrides::resolve(&spec, &parsed);
        assert_eq!(report.applied.len(), 2);
        assert!(report.problems.is_empty());
        // The accent override landed on the token gpui-kit and widgets read.
        assert_ne!(tokens.accent_color, lace_gpui::build(&spec).accent_color);
    }

    #[test]
    fn style_defaults_match_lacestyle() {
        let style = LaceStyle::preset("midnight").expect("a preset");
        let defaults = StyleDoc::default();
        assert_eq!(defaults.control_height, style.control_height);
        assert_eq!(defaults.splitter_length, style.splitter_length);
        assert_eq!(defaults.field_outline, style.field_outline);
        assert_eq!(defaults.scrollbar_width, style.scrollbar_width);
        assert_eq!(defaults.scrollbar_rest, style.scrollbar_rest);
        assert_eq!(defaults.scrollbar_grow_ms, style.scrollbar_grow_ms);
        assert_eq!(defaults.scrollbar_overlay, style.scrollbar_overlay);
        assert_eq!(defaults.font_scale, style.font_scale);
        assert!(!style.pill_tabs);
        assert_eq!(style.pill_radius, None);
    }

    #[test]
    fn sample_document_loads() {
        let text = include_str!("../examples/sample.studio.json");
        let loaded = load_document(text).expect("sample.studio.json is valid");
        assert_eq!(loaded.spec.name, "violet_haze");
        assert!(!loaded.overrides.is_empty());
    }
}

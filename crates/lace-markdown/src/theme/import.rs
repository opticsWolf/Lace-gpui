//! Imported themes → `SyntaxPalette`.
//!
//! Two sources are supported:
//!
//! - Syntect `Theme` / `.tmTheme` XML (feature `syntect`);
//! - VSCode JSONC colour themes (feature `vscode-jsonc`).
//!
//! Both resolve semantic roles through the ordered probe stacks in
//! [`super::mapping`], apply the documented fallback chains, and return a
//! [`ConversionReport`] describing everything approximate or lost.

#![cfg_attr(
    not(any(feature = "syntect", feature = "vscode-jsonc")),
    allow(dead_code)
)]

use std::fmt;

use super::mapping;
use super::palette::{
    Color, EditorColors, RoleStyle, StatusColors, SyntaxColors, SyntaxPalette, SyntaxRole,
};
#[cfg(any(feature = "syntect", feature = "vscode-jsonc"))]
use super::palette::FontStyle;
use super::report::ConversionReport;

/// A theme file or source could not be imported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    Parse(String),
    Io(String),
    Unsupported(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(message) => write!(f, "could not parse theme: {message}"),
            Self::Io(message) => write!(f, "could not read theme: {message}"),
            Self::Unsupported(message) => write!(f, "unsupported theme: {message}"),
        }
    }
}

impl std::error::Error for ImportError {}

fn default_foreground_for(background: Color) -> Color {
    if background.luminance() < 0.5 {
        Color::rgb(0xd4, 0xd4, 0xd4)
    } else {
        Color::rgb(0x1f, 0x1f, 0x1f)
    }
}

fn default_missing_role(role: SyntaxRole, foreground: Color) -> RoleStyle {
    match role {
        SyntaxRole::Emphasis => RoleStyle::italic(foreground),
        SyntaxRole::EmphasisStrong => RoleStyle::bold(foreground),
        _ => RoleStyle::new(foreground),
    }
}

fn resolve_role(
    role: SyntaxRole,
    resolved: &mut [Option<RoleStyle>],
    foreground: Color,
    report: &mut ConversionReport,
    depth: usize,
) -> RoleStyle {
    if let Some(style) = resolved[role.index()].clone() {
        return style;
    }
    if depth <= 8 {
        for fallback in mapping::mapping(role).fallbacks {
            let style = resolve_role(*fallback, resolved, foreground, report, depth + 1);
            report.push_inferred(role.key(), fallback.key());
            resolved[role.index()] = Some(style.clone());
            return style;
        }
    }
    let style = default_missing_role(role, foreground);
    report.push_inferred(role.key(), "foreground");
    resolved[role.index()] = Some(style.clone());
    style
}

fn role_color(
    resolved: &[Option<RoleStyle>],
    role: SyntaxRole,
    foreground: Color,
) -> Color {
    resolved[role.index()]
        .as_ref()
        .map(|style| style.foreground)
        .unwrap_or(foreground)
}

/// Resolve direct probe results into a complete palette with fallbacks,
/// GPUI-only role defaults and derived status colours.
fn finish_palette(
    editor: EditorColors,
    direct: &[Option<RoleStyle>],
    report: &mut ConversionReport,
) -> SyntaxPalette {
    let foreground = editor.foreground;
    let mut resolved: Vec<Option<RoleStyle>> = direct.to_vec();
    if resolved.len() != 41 {
        resolved.resize(41, None);
    }

    for role in SyntaxRole::ALL {
        if mapping::mapping(role).gpui_only {
            resolved[role.index()] = None;
            continue;
        }
        resolve_role(role, &mut resolved, foreground, report, 0);
    }

    // GPUI-only roles have no standard TextMate equivalent.
    let comment_fg = role_color(&resolved, SyntaxRole::Comment, foreground);
    let type_fg = role_color(&resolved, SyntaxRole::Type, foreground);
    let hint_foreground = comment_fg.mix(type_fg, 0.3);
    let predictive_foreground = comment_fg;
    for role in SyntaxRole::ALL {
        if !mapping::mapping(role).gpui_only {
            continue;
        }
        let style = match role {
            SyntaxRole::Hint => RoleStyle::new(hint_foreground),
            SyntaxRole::Predictive => RoleStyle::new(predictive_foreground),
            SyntaxRole::Primary | _ => RoleStyle::new(foreground),
        };
        resolved[role.index()] = Some(style);
        report.push_defaulted_gpui_only(role.key());
    }

    let mut syntax = SyntaxColors::monochrome(foreground);
    for role in SyntaxRole::ALL {
        if let Some(style) = resolved[role.index()].clone() {
            syntax.set(role, style);
        }
    }

    let error = role_color(&resolved, SyntaxRole::Tag, foreground);
    let warning = role_color(&resolved, SyntaxRole::Constant, foreground)
        .mix(role_color(&resolved, SyntaxRole::Number, foreground), 0.5);
    let info = role_color(&resolved, SyntaxRole::Type, foreground);
    let success = role_color(&resolved, SyntaxRole::String, foreground);
    let hint = role_color(&resolved, SyntaxRole::Comment, foreground)
        .mix(role_color(&resolved, SyntaxRole::Type, foreground), 0.3);
    let status = StatusColors::from_foregrounds(
        editor.background,
        error,
        warning,
        info,
        success,
        hint,
    );
    report.push_warning(
        "source theme has no status colours; status colours were derived from syntax/editor colours",
    );

    SyntaxPalette {
        editor,
        status,
        syntax,
    }
}

// ---------------------------------------------------------------------------
// Syntect / .tmTheme
// ---------------------------------------------------------------------------

#[cfg(feature = "syntect")]
fn syntect_flags_to_role(
    flags: syntect::highlighting::FontStyle,
    role: SyntaxRole,
    report: &mut ConversionReport,
) -> (Option<FontStyle>, Option<u16>) {
    use syntect::highlighting::FontStyle as Syn;

    let italic = flags.contains(Syn::ITALIC);
    let underline = flags.contains(Syn::UNDERLINE);
    if italic && underline {
        report.push_warning(format!(
            "`{}`: source uses both italic and underline; GPUI stores one font style, kept italic",
            role.key()
        ));
    }
    let font_style = if italic {
        Some(FontStyle::Italic)
    } else if underline {
        Some(FontStyle::Underline)
    } else {
        None
    };
    let font_weight = if flags.contains(Syn::BOLD) {
        Some(700)
    } else {
        None
    };
    (font_style, font_weight)
}

/// True when at least one theme selector matching `stack` is specific to
/// `role` (equal to, or narrower than, one of the role's own mapping scopes).
///
/// A broad `comment` rule also matches a `comment.block.documentation` probe
/// stack by TextMate prefix semantics; without this check `comment.doc` would
/// look directly defined instead of being reported as inferred from `comment`.
#[cfg(feature = "syntect")]
fn syntect_rule_is_role_specific(
    theme: &syntect::highlighting::Theme,
    stack: &[syntect::parsing::Scope],
    role: SyntaxRole,
) -> bool {
    let role_scopes = mapping::mapping(role).scopes;
    for item in &theme.scopes {
        for selector in &item.scope.selectors {
            if selector.does_match(stack).is_none() {
                continue;
            }
            let Some(last) = selector.path.scopes.last() else {
                continue;
            };
            let selector_scope = last.build_string();
            if role_scopes.iter().any(|scope| {
                selector_scope == *scope
                    || selector_scope
                        .strip_prefix(scope)
                        .is_some_and(|rest| rest.starts_with('.'))
            }) {
                return true;
            }
        }
    }
    false
}

/// Import a Syntect `Theme` into a canonical palette.
#[cfg(feature = "syntect")]
pub fn from_syntect_theme(
    theme: &syntect::highlighting::Theme,
) -> (SyntaxPalette, ConversionReport) {
    use std::str::FromStr;

    use syntect::highlighting::Highlighter;
    use syntect::parsing::Scope;

    use super::syntect::from_syntect_color;

    let mut report = ConversionReport::new();
    if theme
        .name
        .as_deref()
        .is_none_or(|name| name.trim().is_empty())
    {
        report.push_warning("theme has no name");
    }

    let settings = &theme.settings;
    let background = match settings.background {
        Some(color) => from_syntect_color(color),
        None => {
            report.push_warning("theme has no background setting; using a neutral dark background");
            Color::rgb(0x1e, 0x1e, 0x1e)
        }
    };
    let foreground = match settings.foreground {
        Some(color) => from_syntect_color(color),
        None => {
            report.push_warning("theme has no foreground setting; using a readable fallback");
            default_foreground_for(background)
        }
    };
    // What Syntect's default style paints without a matching rule.
    let default_syntect_bg = settings
        .background
        .map(from_syntect_color)
        .unwrap_or(Color::WHITE);

    let editor = EditorColors {
        background,
        foreground,
        active_line: settings
            .line_highlight
            .map(from_syntect_color)
            .unwrap_or_else(|| background.mix(foreground, 0.06)),
        line_number: settings
            .gutter_foreground
            .map(from_syntect_color)
            .unwrap_or_else(|| background.mix(foreground, 0.55)),
        active_line_number: foreground,
        gutter: settings
            .gutter
            .map(from_syntect_color)
            .unwrap_or(background),
        invisible: background.mix(foreground, 0.45),
        caret: settings.caret.map(from_syntect_color),
        selection: settings.selection.map(from_syntect_color),
    };

    let highlighter = Highlighter::new(theme);
    let mut direct: Vec<Option<RoleStyle>> = vec![None; 41];
    for role in SyntaxRole::ALL {
        let entry = mapping::mapping(role);
        if entry.gpui_only {
            continue;
        }
        for probe in entry.probes {
            let mut scopes = Vec::with_capacity(probe.len());
            let mut valid = true;
            for scope_text in *probe {
                match Scope::from_str(scope_text) {
                    Ok(scope) => scopes.push(scope),
                    Err(_) => {
                        valid = false;
                        break;
                    }
                }
            }
            if !valid {
                continue;
            }
            let modifier = highlighter.style_mod_for_stack(&scopes);
            if modifier.foreground.is_none()
                && modifier.background.is_none()
                && modifier.font_style.is_none()
            {
                continue;
            }
            if !syntect_rule_is_role_specific(theme, &scopes, role) {
                continue;
            }
            let style = highlighter.style_for_stack(&scopes);
            let background_color = from_syntect_color(style.background);
            if background_color != default_syntect_bg && background_color != background {
                report.push_dropped_background(role.key(), background_color);
            }
            let (font_style, font_weight) =
                syntect_flags_to_role(style.font_style, role, &mut report);
            direct[role.index()] = Some(RoleStyle {
                foreground: from_syntect_color(style.foreground),
                font_style,
                font_weight,
            });
            break;
        }
    }

    let palette = finish_palette(editor, &direct, &mut report);
    (palette, report)
}

/// Import a `.tmTheme` XML theme from a seekable reader.
#[cfg(feature = "syntect")]
pub fn from_tmtheme_reader<R: std::io::BufRead + std::io::Seek>(
    reader: &mut R,
) -> Result<(SyntaxPalette, ConversionReport), ImportError> {
    let theme = syntect::highlighting::ThemeSet::load_from_reader(reader)
        .map_err(|error| ImportError::Parse(error.to_string()))?;
    Ok(from_syntect_theme(&theme))
}

/// Import a `.tmTheme` XML theme from a string.
#[cfg(feature = "syntect")]
pub fn from_tmtheme_str(
    text: &str,
) -> Result<(SyntaxPalette, ConversionReport), ImportError> {
    let mut cursor = std::io::Cursor::new(text.as_bytes().to_vec());
    from_tmtheme_reader(&mut cursor)
}

/// Import a `.tmTheme` XML theme from a file.
#[cfg(feature = "syntect")]
pub fn from_tmtheme_file(
    path: impl AsRef<std::path::Path>,
) -> Result<(SyntaxPalette, ConversionReport), ImportError> {
    let file = std::fs::File::open(path).map_err(|error| ImportError::Io(error.to_string()))?;
    let mut reader = std::io::BufReader::new(file);
    from_tmtheme_reader(&mut reader)
}

// ---------------------------------------------------------------------------
// VSCode JSONC
// ---------------------------------------------------------------------------

#[cfg(feature = "vscode-jsonc")]
#[derive(Clone, Debug, Default)]
struct VscRule {
    selectors: Vec<String>,
    foreground: Option<Color>,
    background: Option<Color>,
    font_style: Option<FontStyle>,
    font_weight: Option<u16>,
}

#[cfg(feature = "vscode-jsonc")]
#[derive(Clone, Debug, Default)]
struct MergedVscStyle {
    foreground: Option<Color>,
    background: Option<Color>,
    font_style: Option<FontStyle>,
    font_weight: Option<u16>,
}

#[cfg(feature = "vscode-jsonc")]
impl MergedVscStyle {
    fn is_empty(&self) -> bool {
        self.foreground.is_none()
            && self.background.is_none()
            && self.font_style.is_none()
            && self.font_weight.is_none()
    }
}

/// Match a VSCode/TextMate selector (possibly a parent chain separated by
/// whitespace) against a probe stack. Returns an approximate specificity
/// score; higher wins, later rules break ties.
#[cfg(feature = "vscode-jsonc")]
fn selector_match(selector: &str, stack: &[&str]) -> Option<f64> {
    let parts: Vec<&str> = selector.split_whitespace().collect();
    if parts.is_empty() {
        return None;
    }
    let mut stack_index = 0usize;
    let mut atoms = 0usize;
    for part in &parts {
        let mut matched = false;
        while stack_index < stack.len() {
            let candidate = stack[stack_index];
            stack_index += 1;
            let is_match = candidate == *part
                || candidate
                    .strip_prefix(part)
                    .is_some_and(|rest| rest.starts_with('.'));
            if is_match {
                atoms += part.split('.').count();
                matched = true;
                break;
            }
        }
        if !matched {
            return None;
        }
    }
    Some(atoms as f64 * 100.0 + parts.len() as f64)
}

#[cfg(feature = "vscode-jsonc")]
fn selector_targets_role(selector: &str, role_scopes: &[&str]) -> bool {
    let Some(last) = selector.split_whitespace().last() else {
        return false;
    };
    role_scopes.iter().any(|scope| {
        last == *scope
            || last
                .strip_prefix(scope)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

#[cfg(feature = "vscode-jsonc")]
fn match_vscode_rules(
    rules: &[VscRule],
    stack: &[&str],
    role_scopes: &[&str],
) -> Option<MergedVscStyle> {
    let mut matches: Vec<(f64, usize, &VscRule)> = Vec::new();
    for (index, rule) in rules.iter().enumerate() {
        let mut best: Option<f64> = None;
        for selector in &rule.selectors {
            if !selector_targets_role(selector, role_scopes) {
                continue;
            }
            if let Some(score) = selector_match(selector, stack) {
                best = Some(best.map_or(score, |current| current.max(score)));
            }
        }
        if let Some(score) = best {
            matches.push((score, index, rule));
        }
    }
    if matches.is_empty() {
        return None;
    }
    matches.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.cmp(&b.1))
    });
    let mut merged = MergedVscStyle::default();
    for (_, _, rule) in matches {
        if rule.foreground.is_some() {
            merged.foreground = rule.foreground;
        }
        if rule.background.is_some() {
            merged.background = rule.background;
        }
        if rule.font_style.is_some() {
            merged.font_style = rule.font_style;
        }
        if rule.font_weight.is_some() {
            merged.font_weight = rule.font_weight;
        }
    }
    if merged.is_empty() {
        None
    } else {
        Some(merged)
    }
}

/// Import a VSCode colour theme (JSONC: comments and trailing commas allowed).
#[cfg(feature = "vscode-jsonc")]
pub fn from_vscode_jsonc(
    text: &str,
) -> Result<(SyntaxPalette, ConversionReport), ImportError> {
    use jsonc_parser::{JsonValue, parse_to_value};

    let parsed = parse_to_value(text, &Default::default())
        .map_err(|error| ImportError::Parse(error.to_string()))?;
    let Some(value) = parsed else {
        return Err(ImportError::Parse("empty JSONC document".into()));
    };
    let JsonValue::Object(root) = value else {
        return Err(ImportError::Parse(
            "expected a JSON object at the theme root".into(),
        ));
    };

    let mut report = ConversionReport::new();
    if root
        .get_string("name")
        .is_none_or(|name| name.trim().is_empty())
    {
        report.push_warning("theme has no name");
    }
    if root.get_string("include").is_some() {
        report.push_warning("theme `include` files are not followed");
    }
    if root.get_object("semanticTokenColors").is_some() {
        report.push_warning(
            "VSCode `semanticTokenColors` are not mapped; textMate `tokenColors` are used",
        );
    }

    let declared_type = root.get_string("type").map(|value| value.to_ascii_lowercase());
    if matches!(
        declared_type.as_deref(),
        Some("hc-black") | Some("hc-light") | Some("high contrast")
    ) {
        report.push_warning("high-contrast VSCode theme imported as ordinary light/dark");
    }

    let parse_color_value = |value: Option<&JsonValue>| -> Option<Color> {
        match value {
            Some(JsonValue::String(text)) => Color::parse_hex(text),
            _ => None,
        }
    };
    let colors = root.get_object("colors");
    let color_key = |key: &str| -> Option<Color> {
        colors.and_then(|colors| parse_color_value(colors.get(key)))
    };

    let background_hint = color_key("editor.background");
    let dark = match declared_type.as_deref() {
        Some("light") | Some("hc-light") => false,
        Some("dark") | Some("hc-black") => true,
        _ => background_hint
            .map(|color| color.luminance() < 0.5)
            .unwrap_or(true),
    };
    let background = match background_hint {
        Some(color) => color,
        None => {
            report.push_warning(
                "theme has no colors.editor.background; using a neutral appearance fallback",
            );
            if dark {
                Color::rgb(0x1e, 0x1e, 0x1e)
            } else {
                Color::rgb(0xff, 0xff, 0xff)
            }
        }
    };
    let foreground = match color_key("editor.foreground") {
        Some(color) => color,
        None => {
            report.push_warning(
                "theme has no colors.editor.foreground; using a readable fallback",
            );
            default_foreground_for(background)
        }
    };
    let editor = EditorColors {
        background,
        foreground,
        active_line: color_key("editor.lineHighlightBackground")
            .unwrap_or_else(|| background.mix(foreground, 0.06)),
        line_number: color_key("editorLineNumber.foreground")
            .unwrap_or_else(|| background.mix(foreground, 0.55)),
        active_line_number: color_key("editorLineNumber.activeForeground")
            .unwrap_or(foreground),
        gutter: color_key("editorGutter.background").unwrap_or(background),
        invisible: color_key("editorWhitespace.foreground")
            .unwrap_or_else(|| background.mix(foreground, 0.45)),
        caret: color_key("editorCursor.foreground"),
        selection: color_key("editor.selectionBackground"),
    };

    let mut rules: Vec<VscRule> = Vec::new();
    match root.get_array("tokenColors") {
        Some(token_colors) => {
            collect_vscode_rules(&token_colors, &mut rules, &mut report);
        }
        None => report.push_warning(
            "VSCode theme has no `tokenColors`; roles fall back to the editor foreground",
        ),
    }

    let mut direct: Vec<Option<RoleStyle>> = vec![None; 41];
    for role in SyntaxRole::ALL {
        let entry = mapping::mapping(role);
        if entry.gpui_only {
            continue;
        }
        for probe in entry.probes {
            let Some(merged) = match_vscode_rules(&rules, probe, entry.scopes) else {
                continue;
            };
            if let Some(background_color) = merged.background {
                if background_color != background {
                    report.push_dropped_background(role.key(), background_color);
                }
            }
            direct[role.index()] = Some(RoleStyle {
                foreground: merged.foreground.unwrap_or(foreground),
                font_style: merged.font_style,
                font_weight: merged.font_weight,
            });
            break;
        }
    }

    let palette = finish_palette(editor, &direct, &mut report);
    Ok((palette, report))
}

#[cfg(feature = "vscode-jsonc")]
fn collect_vscode_rules(
    token_colors: &jsonc_parser::JsonArray<'_>,
    rules: &mut Vec<VscRule>,
    report: &mut ConversionReport,
) {
    use jsonc_parser::JsonValue;

    for entry in token_colors.clone() {
        let JsonValue::Object(entry) = entry else {
            report.push_warning("ignored a non-object `tokenColors` entry");
            continue;
        };
        let mut selectors = Vec::new();
        match entry.get("scope") {
            Some(JsonValue::String(scope)) => {
                selectors.extend(
                    scope
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned),
                );
            }
            Some(JsonValue::Array(scopes)) => {
                for scope in scopes.clone() {
                    match scope {
                        JsonValue::String(scope) => selectors.extend(
                            scope
                                .split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(ToOwned::to_owned),
                        ),
                        _ => report.push_warning("ignored a non-string scope selector"),
                    }
                }
            }
            Some(JsonValue::Null) | None => {}
            Some(_) => report.push_warning("ignored a tokenColors entry with invalid `scope`"),
        }
        if selectors.is_empty() {
            report.push_warning("ignored a tokenColors entry without a scope selector");
            continue;
        }
        let Some(JsonValue::Object(settings)) = entry.get("settings") else {
            report.push_warning("ignored a tokenColors entry without `settings`");
            continue;
        };
        let parse_setting_color = |key: &str, report: &mut ConversionReport| -> Option<Color> {
            match settings.get(key) {
                None | Some(JsonValue::Null) => None,
                Some(JsonValue::String(text)) => {
                    let color = Color::parse_hex(text);
                    if color.is_none() {
                        report.push_warning(format!(
                            "ignored invalid `{key}` colour `{text}` in tokenColors"
                        ));
                    }
                    color
                }
                Some(_) => {
                    report.push_warning(format!(
                        "ignored non-string `{key}` colour in tokenColors"
                    ));
                    None
                }
            }
        };
        let foreground = parse_setting_color("foreground", report);
        let background = parse_setting_color("background", report);

        let mut font_style = None;
        let mut font_weight = None;
        if let Some(font_style_text) = settings.get_string("fontStyle") {
            let mut bold = false;
            let mut italic = false;
            let mut underline = false;
            for token in font_style_text.split_whitespace() {
                match token.to_ascii_lowercase().as_str() {
                    "bold" => bold = true,
                    "italic" => italic = true,
                    "underline" => underline = true,
                    "strikethrough" => report.push_warning(
                        "VSCode `strikethrough` font style is not supported by GPUI syntax styles",
                    ),
                    "normal" | "" => {}
                    other => report.push_warning(format!(
                        "ignored unknown VSCode fontStyle token `{other}`"
                    )),
                }
            }
            if italic && underline {
                report.push_warning(
                    "tokenColors entry uses both italic and underline; GPUI stores one font style, kept italic",
                );
            }
            if italic {
                font_style = Some(FontStyle::Italic);
            } else if underline {
                font_style = Some(FontStyle::Underline);
            }
            if bold {
                font_weight = Some(700);
            }
        }
        let rule = VscRule {
            selectors,
            foreground,
            background,
            font_style,
            font_weight,
        };
        if rule.foreground.is_none()
            && rule.background.is_none()
            && rule.font_style.is_none()
            && rule.font_weight.is_none()
        {
            continue;
        }
        rules.push(rule);
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finish_palette_applies_fallbacks_and_defaults_gpui_only() {
        let editor = EditorColors::defaults_for(true);
        let mut direct: Vec<Option<RoleStyle>> = vec![None; 41];
        direct[SyntaxRole::String.index()] =
            Some(RoleStyle::new(Color::rgb(10, 200, 10)));
        direct[SyntaxRole::Comment.index()] =
            Some(RoleStyle::new(Color::rgb(120, 120, 120)));
        let mut report = ConversionReport::new();
        let palette = finish_palette(editor, &direct, &mut report);
        assert_eq!(
            palette.syntax.string.foreground,
            Color::rgb(10, 200, 10)
        );
        assert_eq!(
            palette.syntax.string_regex.foreground,
            Color::rgb(10, 200, 10)
        );
        assert_eq!(
            palette.syntax.comment_doc.foreground,
            Color::rgb(120, 120, 120)
        );
        for role in ["hint", "predictive", "primary"] {
            assert!(report.defaulted_gpui_only_roles.iter().any(|r| r == role));
        }
        assert!(report
            .inferred_roles
            .iter()
            .any(|entry| entry.role == "string.regex" && entry.source == "string"));
        assert!(!report.warnings.is_empty());
    }
}

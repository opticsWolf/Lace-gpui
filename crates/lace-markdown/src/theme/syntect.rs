//! `SyntaxPalette` → Syntect `Theme`.
//!
//! Rules are emitted specific-scope-before-broad, one `ThemeItem` per scope,
//! with the role's foreground and translated font flags. Syntect settings take
//! the editor fields from section 7.5 of the plan; status colours have no
//! Syntect equivalent and stay in `SyntaxPalette`.

use std::str::FromStr;

use syntect::highlighting::{
    Color as SyntectColor, FontStyle as SyntectFontStyle, StyleModifier, Theme, ThemeItem,
    ThemeSettings,
};
use syntect::highlighting::ScopeSelectors;

use super::mapping;
use super::palette::{Color, FontStyle, RoleStyle, SyntaxPalette, SyntaxRole};
use super::report::ConversionReport;

/// Convert a palette colour to Syntect's RGBA colour.
pub fn to_syntect_color(color: Color) -> SyntectColor {
    let [r, g, b, a] = color.to_rgba();
    SyntectColor { r, g, b, a }
}

/// Convert a Syntect colour to a palette colour.
pub fn from_syntect_color(color: SyntectColor) -> Color {
    Color::new(color.r, color.g, color.b, color.a)
}

/// Translates a role's font style/weight to Syntect flags.
///
/// GPUI weight >= 600 maps to `BOLD`; other numeric weights collapse. The
/// report records weights that lose information.
pub fn style_modifier_for_role(
    role: SyntaxRole,
    style: &RoleStyle,
    report: &mut ConversionReport,
) -> StyleModifier {
    let mut flags = SyntectFontStyle::empty();
    match style.font_style {
        Some(FontStyle::Italic) => flags |= SyntectFontStyle::ITALIC,
        Some(FontStyle::Underline) => flags |= SyntectFontStyle::UNDERLINE,
        Some(FontStyle::Normal) | None => {}
    }
    if let Some(weight) = style.font_weight {
        let bold = weight >= 600;
        if bold {
            flags |= SyntectFontStyle::BOLD;
            if weight != 700 {
                report.push_weight_collapse(role.key(), weight, true);
            }
        } else if weight != 400 {
            report.push_weight_collapse(role.key(), weight, false);
        }
    }
    StyleModifier {
        foreground: Some(to_syntect_color(style.foreground)),
        background: None,
        font_style: (!flags.is_empty()).then_some(flags),
    }
}

/// Convert a palette to a Syntect `Theme` with no report.
pub fn palette_to_syntect(palette: &SyntaxPalette) -> Theme {
    palette_to_syntect_with_report(palette).0
}

/// Convert a palette to a Syntect `Theme`, reporting collapsed weights and
/// other loss.
pub fn palette_to_syntect_with_report(palette: &SyntaxPalette) -> (Theme, ConversionReport) {
    let mut report = ConversionReport::new();
    let settings = ThemeSettings {
        background: Some(to_syntect_color(palette.editor.background)),
        foreground: Some(to_syntect_color(palette.editor.foreground)),
        caret: Some(to_syntect_color(
            palette.editor.caret.unwrap_or(palette.editor.foreground),
        )),
        line_highlight: Some(to_syntect_color(palette.editor.active_line)),
        gutter: Some(to_syntect_color(palette.editor.gutter)),
        gutter_foreground: Some(to_syntect_color(palette.editor.line_number)),
        selection: palette.editor.selection.map(to_syntect_color),
        ..ThemeSettings::default()
    };

    // (specificity atoms, original role order, scope text, modifier)
    let mut rules: Vec<(usize, usize, String, StyleModifier)> = Vec::new();
    let mut order = 0usize;
    for role in SyntaxRole::ALL {
        let entry = mapping::mapping(role);
        if entry.gpui_only {
            // GPUI-only roles have no standard TextMate scope; they are
            // deliberately omitted from Syntect output.
            continue;
        }
        let modifier = style_modifier_for_role(role, palette.get(role), &mut report);
        for scope in entry.scopes {
            let atoms = scope.split_whitespace().map(|s| s.split('.').count()).sum();
            rules.push((atoms, order, (*scope).to_owned(), modifier));
            order += 1;
        }
    }
    // Specific scopes first; stable for equal specificity.
    rules.sort_by(|a, b| b.0.cmp(&a.0));

    let mut scopes = Vec::with_capacity(rules.len());
    for (_, _, scope_text, modifier) in rules {
        match ScopeSelectors::from_str(&scope_text) {
            Ok(scope) => scopes.push(ThemeItem { scope, style: modifier }),
            Err(error) => report.push_warning(format!(
                "could not parse generated scope `{scope_text}`: {error}"
            )),
        }
    }

    let theme = Theme {
        name: None,
        author: None,
        settings,
        scopes,
    };
    (theme, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use syntect::highlighting::Highlighter;
    use syntect::parsing::Scope;

    fn style_for(theme: &Theme, stack: &[&str]) -> syntect::highlighting::Style {
        let highlighter = Highlighter::new(theme);
        let scopes: Vec<Scope> = stack
            .iter()
            .map(|s| Scope::from_str(s).expect("valid probe scope"))
            .collect();
        highlighter.style_for_stack(&scopes)
    }

    #[test]
    fn specific_scopes_win_over_broad_fallbacks() {
        let mut palette = SyntaxPalette::default();
        palette.syntax.string = RoleStyle::new(Color::rgb(0, 200, 0));
        palette.syntax.string_regex = RoleStyle::new(Color::rgb(200, 0, 200));
        palette.syntax.string_escape = RoleStyle::new(Color::rgb(200, 200, 0));
        palette.syntax.keyword = RoleStyle::new(Color::rgb(0, 0, 200));
        palette.syntax.operator = RoleStyle::new(Color::rgb(0, 200, 200));
        let theme = palette_to_syntect(&palette);

        let regex = style_for(&theme, &["source.rust", "string.regexp.rust"]);
        assert_eq!(regex.foreground, to_syntect_color(Color::rgb(200, 0, 200)));
        let string = style_for(&theme, &["source.rust", "string.quoted.double.rust"]);
        assert_eq!(string.foreground, to_syntect_color(Color::rgb(0, 200, 0)));
        let escape = style_for(&theme, &["source.rust", "constant.character.escape.rust"]);
        assert_eq!(escape.foreground, to_syntect_color(Color::rgb(200, 200, 0)));
        let operator = style_for(&theme, &["source.rust", "keyword.operator.rust"]);
        assert_eq!(operator.foreground, to_syntect_color(Color::rgb(0, 200, 200)));
        let keyword = style_for(&theme, &["source.rust", "keyword.control.rust"]);
        assert_eq!(keyword.foreground, to_syntect_color(Color::rgb(0, 0, 200)));
    }

    #[test]
    fn settings_map_from_editor_colors() {
        let mut palette = SyntaxPalette::default();
        palette.editor.background = Color::rgb(10, 20, 30);
        palette.editor.foreground = Color::rgb(210, 220, 230);
        palette.editor.active_line = Color::rgb(40, 50, 60);
        palette.editor.line_number = Color::rgb(90, 100, 110);
        palette.editor.gutter = Color::rgb(15, 25, 35);
        palette.editor.selection = Some(Color::rgb(70, 80, 90));
        let theme = palette_to_syntect(&palette);
        assert_eq!(
            theme.settings.background,
            Some(to_syntect_color(Color::rgb(10, 20, 30)))
        );
        assert_eq!(
            theme.settings.foreground,
            Some(to_syntect_color(Color::rgb(210, 220, 230)))
        );
        assert_eq!(
            theme.settings.line_highlight,
            Some(to_syntect_color(Color::rgb(40, 50, 60)))
        );
        assert_eq!(
            theme.settings.gutter_foreground,
            Some(to_syntect_color(Color::rgb(90, 100, 110)))
        );
        assert_eq!(
            theme.settings.gutter,
            Some(to_syntect_color(Color::rgb(15, 25, 35)))
        );
        assert_eq!(
            theme.settings.selection,
            Some(to_syntect_color(Color::rgb(70, 80, 90)))
        );
    }

    #[test]
    fn weights_ge_600_become_bold_and_are_reported() {
        let mut palette = SyntaxPalette::default();
        palette.syntax.keyword =
            RoleStyle::new(Color::rgb(1, 2, 3)).with_font_weight(600);
        palette.syntax.string =
            RoleStyle::new(Color::rgb(4, 5, 6)).with_font_weight(500);
        palette.syntax.function =
            RoleStyle::new(Color::rgb(7, 8, 9)).with_font_weight(700);
        let (theme, report) = palette_to_syntect_with_report(&palette);
        let keyword = style_for(&theme, &["source.rust", "keyword.control.rust"]);
        assert!(keyword.font_style.contains(SyntectFontStyle::BOLD));
        let string = style_for(&theme, &["source.rust", "string.quoted.double.rust"]);
        assert!(!string.font_style.contains(SyntectFontStyle::BOLD));
        let function = style_for(&theme, &["source.rust", "entity.name.function.rust"]);
        assert!(function.font_style.contains(SyntectFontStyle::BOLD));
        assert!(report
            .weights_collapsed_to_bold
            .iter()
            .any(|w| w.role == "keyword" && w.original_weight == 600 && w.bold));
        assert!(report
            .weights_collapsed_to_bold
            .iter()
            .any(|w| w.role == "string" && w.original_weight == 500 && !w.bold));
        assert!(!report
            .weights_collapsed_to_bold
            .iter()
            .any(|w| w.role == "function"));
    }

    #[test]
    fn font_style_flags_translate() {
        let mut palette = SyntaxPalette::default();
        palette.syntax.emphasis = RoleStyle::italic(Color::rgb(1, 1, 1));
        palette.syntax.link_uri = RoleStyle::new(Color::rgb(2, 2, 2))
            .with_font_style(FontStyle::Underline);
        let theme = palette_to_syntect(&palette);
        let emphasis = style_for(&theme, &["text.html.markdown", "markup.italic.markdown"]);
        assert!(emphasis.font_style.contains(SyntectFontStyle::ITALIC));
        let link = style_for(
            &theme,
            &["text.html.markdown", "markup.underline.link.markdown"],
        );
        assert!(link.font_style.contains(SyntectFontStyle::UNDERLINE));
    }
}

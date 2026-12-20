//! Lace `Tokens` → `SyntaxPalette` derivation and GPUI `HighlightTheme`
//! installation.
//!
//! Phase 1 of the Mordant integration (plan sections 7.2 and 7.8). The
//! canonical palette is derived from Lace tokens with Lace's own OKLab
//! contrast engine, then bridged into gpui-component's `HighlightTheme`
//! through JSON. `skin::publish` installs it after `apply_tokens` and before
//! `Theme::sync_base`, so code/text defaults and the highlighter switch
//! atomically with the rest of the theme.
//!
//! Imported Zed/VSCode/`.tmTheme` syntax overrides are not persisted in
//! `ThemeSpec`/`ThemeOverrides` yet; Phase 1 keeps Lace-derived palettes
//! canonical.

use std::sync::Arc;

use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::theme::Theme;
use lace_markdown::theme::palette::{
    Color, EditorColors, RoleStyle, StatusColors, SyntaxColors, SyntaxPalette,
};
use lace_markdown::theme::zed::{self, Appearance};
use serde_json::Value;

use crate::color::{self, Rgba};
use crate::engine::Tokens;

/// Stable, human-readable highlight theme name for a Lace theme.
pub fn highlight_theme_name(theme_name: &str) -> String {
    let name = theme_name.trim();
    if name.is_empty() {
        "Lace".to_owned()
    } else {
        format!("Lace {name}")
    }
}

/// Derive Lace's canonical `SyntaxPalette` from resolved tokens.
///
/// The editor/code background is `Tokens::color_mid` — the same surface
/// gpui-component's `TextViewStyle` uses for code blocks (`theme.muted`) —
/// so editor defaults and fenced code agree. Every syntax role is ensured to
/// at least 4.5:1 contrast against that background via Lace's OKLab contrast
/// engine, while keeping the anchor's hue. The derivation is deterministic.
pub fn palette_for_tokens(tokens: &Tokens) -> SyntaxPalette {
    let background_rgba: Rgba = tokens.color_mid;
    let ensure = |anchor: Rgba, floor: f64| -> Color {
        let opaque = [anchor[0], anchor[1], anchor[2], 255];
        let adjusted = color::ensure_contrast(opaque, background_rgba, floor);
        Color::new(adjusted[0], adjusted[1], adjusted[2], 255)
    };
    let blend = |a: Rgba, b: Rgba, t: f64| -> Color {
        let mixed = color::mix(a, b, t);
        let opaque = [mixed[0], mixed[1], mixed[2], 255];
        ensure(opaque, 4.5)
    };

    let text = tokens.text;
    let muted = tokens.text_muted;
    let accent = tokens.accent_color;
    let accent_bright = tokens.accent_bright;
    let info = tokens.info;
    let success = tokens.success;
    let warning = tokens.warning;
    let error = tokens.error;
    let foreground = ensure(text, 4.5);
    let background = Color::from_rgba(background_rgba);

    let editor = EditorColors {
        background,
        foreground,
        active_line: Color::from_rgba(color::mix(background_rgba, text, 0.07)),
        line_number: ensure(muted, 3.0),
        active_line_number: foreground,
        gutter: Color::from_rgba(color::mix(background_rgba, text, 0.04)),
        invisible: ensure(color::mix(muted, background_rgba, 0.45), 2.0),
        caret: Some(foreground),
        selection: Some(Color::from_rgba(color::mix(
            background_rgba,
            accent,
            0.35,
        ))),
    };

    let error_fg = ensure(error, 4.5);
    let warning_fg = ensure(warning, 4.5);
    let info_fg = ensure(info, 4.5);
    let success_fg = ensure(success, 4.5);
    let hint_fg = blend(info, muted, 0.35);
    let status = StatusColors::from_foregrounds(
        background,
        error_fg,
        warning_fg,
        info_fg,
        success_fg,
        hint_fg,
    );

    let syntax = SyntaxColors {
        attribute: RoleStyle::new(blend(warning, error, 0.35)),
        boolean: RoleStyle::new(blend(warning, error, 0.25)),
        comment: RoleStyle::new(ensure(muted, 4.5)),
        comment_doc: RoleStyle::new(blend(muted, info, 0.25)),
        constant: RoleStyle::new(blend(warning, accent_bright, 0.15)),
        constructor: RoleStyle::new(blend(info, accent_bright, 0.30)),
        embedded: RoleStyle::new(blend(text, muted, 0.10)),
        emphasis: RoleStyle::italic(foreground),
        emphasis_strong: RoleStyle::bold(foreground),
        enum_: RoleStyle::new(blend(info, warning, 0.25)),
        function: RoleStyle::new(blend(info, accent_bright, 0.25)),
        hint: RoleStyle::new(hint_fg),
        keyword: RoleStyle::new(ensure(accent_bright, 4.5)),
        label: RoleStyle::new(blend(text, accent_bright, 0.25)),
        link_text: RoleStyle::new(blend(accent, info, 0.15)),
        link_uri: RoleStyle::new(blend(accent, info, 0.35)),
        number: RoleStyle::new(ensure(warning, 4.5)),
        operator: RoleStyle::new(blend(muted, accent, 0.25)),
        predictive: RoleStyle::new(blend(muted, text, 0.20)),
        preproc: RoleStyle::new(blend(accent_bright, error, 0.30)),
        primary: RoleStyle::new(foreground),
        property: RoleStyle::new(blend(text, info, 0.20)),
        punctuation: RoleStyle::new(blend(muted, text, 0.15)),
        punctuation_bracket: RoleStyle::new(blend(muted, text, 0.30)),
        punctuation_delimiter: RoleStyle::new(blend(muted, text, 0.10)),
        punctuation_list_marker: RoleStyle::new(blend(muted, accent_bright, 0.35)),
        punctuation_special: RoleStyle::new(blend(muted, accent_bright, 0.20)),
        string: RoleStyle::new(ensure(success, 4.5)),
        string_escape: RoleStyle::new(blend(success, warning, 0.40)),
        string_regex: RoleStyle::new(blend(success, error, 0.35)),
        string_special: RoleStyle::new(blend(success, info, 0.35)),
        string_special_symbol: RoleStyle::new(blend(success, accent_bright, 0.40)),
        tag: RoleStyle::new(error_fg),
        tag_doctype: RoleStyle::new(blend(error, muted, 0.40)),
        text_code_span: RoleStyle::new(blend(text, accent_bright, 0.25)),
        text_literal: RoleStyle::new(blend(text, success, 0.25)),
        title: RoleStyle::new(ensure(accent, 4.5)),
        type_: RoleStyle::new(ensure(info, 4.5)),
        variable: RoleStyle::new(foreground),
        variable_special: RoleStyle::new(blend(text, accent_bright, 0.35)),
        variant: RoleStyle::new(blend(warning, info, 0.35)),
    };

    SyntaxPalette {
        editor,
        status,
        syntax,
    }
}

/// Build the GPUI-ready JSON value for a palette.
///
/// gpui-component 1.0's non-Tree-sitter `HighlightThemeStyle` stub omits the
/// dotted `editor.*` serde renames (its `default-theme.json` and Tree-sitter
/// build use them). Emitting both spellings is harmless to serde's
/// unknown-field handling and makes editor defaults populate on both builds.
fn gpui_json_value(palette: &SyntaxPalette, name: &str, appearance: Appearance) -> Value {
    let mut value = zed::palette_to_json_value(palette, name, appearance);
    if let Some(style) = value
        .get_mut("style")
        .and_then(Value::as_object_mut)
    {
        const EDITOR_ALIASES: [(&str, &str); 6] = [
            ("editor.background", "editor_background"),
            ("editor.foreground", "editor_foreground"),
            ("editor.active_line.background", "editor_active_line"),
            ("editor.line_number", "editor_line_number"),
            ("editor.active_line_number", "editor_active_line_number"),
            ("editor.invisible", "editor_invisible"),
        ];
        for (canonical, alias) in EDITOR_ALIASES {
            if let Some(color) = style.get(canonical).cloned() {
                style.entry(alias.to_owned()).or_insert(color);
            }
        }
    }
    value
}

/// Build the GPUI highlight theme JSON value for a set of tokens.
pub fn highlight_theme_json_value(tokens: &Tokens, name: &str) -> Value {
    let palette = palette_for_tokens(tokens);
    let appearance = if tokens.is_light {
        Appearance::Light
    } else {
        Appearance::Dark
    };
    gpui_json_value(&palette, name, appearance)
}

/// Try to deserialize the derived highlight theme into the actual GPUI type.
pub fn try_highlight_theme_for_tokens(
    tokens: &Tokens,
    name: &str,
) -> Result<HighlightTheme, serde_json::Error> {
    serde_json::from_value(highlight_theme_json_value(tokens, name))
}

/// Derive and bridge the GPUI `HighlightTheme` for a set of tokens.
///
/// The JSON shape is generated by `lace-markdown` and tested against the
/// actual gpui-component type; the fallback only guards `skin::publish`
/// against an upstream schema change in a release build.
pub fn highlight_theme_for_tokens(tokens: &Tokens, name: &str) -> HighlightTheme {
    match try_highlight_theme_for_tokens(tokens, name) {
        Ok(theme) => theme,
        Err(_) => {
            if tokens.is_light {
                (*HighlightTheme::default_light()).clone()
            } else {
                (*HighlightTheme::default_dark()).clone()
            }
        }
    }
}

/// Install the derived highlight theme into a gpui-kit `Theme`.
pub fn install_highlight_theme(theme: &mut Theme, tokens: &Tokens, spec_name: &str) {
    let name = highlight_theme_name(spec_name);
    let derived = highlight_theme_for_tokens(tokens, &name);
    theme.highlight_theme = Arc::new(derived);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::theme::ThemeMode;
    use lace_markdown::theme::palette::SyntaxRole;

    fn rgb(c: Color) -> Rgba {
        c.to_rgba()
    }

    #[test]
    fn every_curated_preset_derives_a_readable_palette() {
        let mut saw_light = false;
        let mut saw_dark = false;
        for spec in crate::themes::ALL {
            let tokens = crate::build(spec);
            if tokens.is_light {
                saw_light = true;
            } else {
                saw_dark = true;
            }
            let palette = palette_for_tokens(&tokens);
            assert_eq!(
                palette.editor.background.to_rgba(),
                tokens.color_mid,
                "{}: editor background should match the TextView code surface",
                spec.name
            );

            let code_bg = tokens.color_mid;
            let fg = rgb(palette.editor.foreground);
            let fg_ratio = color::contrast_ratio(fg, code_bg);
            assert!(
                fg_ratio >= 4.5 - 1e-6,
                "{}: editor foreground contrast {fg_ratio:.2}",
                spec.name
            );
            let line_ratio = color::contrast_ratio(rgb(palette.editor.line_number), code_bg);
            assert!(
                line_ratio >= 3.0 - 1e-6,
                "{}: line number contrast {line_ratio:.2}",
                spec.name
            );

            for role in SyntaxRole::ALL {
                let style = palette.get(role);
                let ratio = color::contrast_ratio(rgb(style.foreground), code_bg);
                assert!(
                    ratio >= 4.5 - 1e-6,
                    "{}: role `{}` contrast {ratio:.2} on code background",
                    spec.name,
                    role.key()
                );
            }
            let emphasis = palette.get(SyntaxRole::Emphasis);
            assert_eq!(emphasis.font_style, Some(lace_markdown::FontStyle::Italic));
            let strong = palette.get(SyntaxRole::EmphasisStrong);
            assert_eq!(strong.font_weight, Some(700));

            // Deterministic derivation.
            assert_eq!(palette, palette_for_tokens(&tokens), "{}", spec.name);
        }
        assert!(saw_light, "curated presets must include a light theme");
        assert!(saw_dark, "curated presets must include a dark theme");
    }

    #[test]
    fn role_colours_are_varied_enough_to_read_as_syntax() {
        for spec in crate::themes::ALL {
            let tokens = crate::build(spec);
            let palette = palette_for_tokens(&tokens);
            let unique = SyntaxRole::ALL
                .into_iter()
                .map(|role| palette.get(role).foreground)
                .collect::<std::collections::BTreeSet<_>>();
            assert!(
                unique.len() >= 8,
                "{}: only {} distinct syntax colours",
                spec.name,
                unique.len()
            );
        }
    }

    #[test]
    fn highlight_theme_deserializes_into_gpui_highlight_theme() {
        for name in ["midnight", "dracula", "light", "solarized_light"] {
            let spec = crate::themes::by_name(name).expect("curated preset");
            let tokens = crate::build(spec);
            let palette = palette_for_tokens(&tokens);
            let highlight_name = highlight_theme_name(spec.name);
            let theme = try_highlight_theme_for_tokens(&tokens, &highlight_name)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(theme.name, highlight_name);
            assert_eq!(
                theme.appearance,
                if tokens.is_light {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                }
            );
            assert!(
                theme.style.syntax.style("keyword").is_some(),
                "{name}: keyword style missing"
            );
            assert!(
                theme.style.syntax.style("comment.doc").is_some(),
                "{name}: comment.doc style missing"
            );
            assert!(
                theme.style.editor_background.is_some(),
                "{name}: editor background missing"
            );
            assert!(
                theme.style.editor_foreground.is_some(),
                "{name}: editor foreground missing"
            );

            // The typed GPUI model preserves Lace's palette for a modeled role.
            let expected = palette.get(SyntaxRole::Keyword).foreground;
            let style = theme.style.syntax.style("keyword").unwrap();
            let hsla = style.color.expect("keyword colour");
            let rgba: gpui_kit::gpui::Rgba = hsla.into();
            let actual = [
                (rgba.r * 255.0).round() as u8,
                (rgba.g * 255.0).round() as u8,
                (rgba.b * 255.0).round() as u8,
                (rgba.a * 255.0).round() as u8,
            ];
            for (a, b) in actual.iter().zip(expected.to_rgba().iter()) {
                assert!(
                    (*a as i16 - *b as i16).abs() <= 1,
                    "{name}: keyword colour {actual:?} != {expected:?}"
                );
            }
        }
    }

    #[test]
    fn install_sets_the_gpui_theme_highlight_theme() {
        let spec = crate::themes::by_name("midnight").unwrap();
        let tokens = crate::build(spec);
        let mut theme = Theme::default();
        install_highlight_theme(&mut theme, &tokens, spec.name);
        assert_eq!(theme.highlight_theme.name, "Lace midnight");
        assert!(theme.highlight_theme.style.editor_background.is_some());
        assert!(theme.highlight_theme.style.syntax.style("string").is_some());
    }

    #[test]
    fn highlight_theme_name_is_stable() {
        assert_eq!(highlight_theme_name("midnight"), "Lace midnight");
        assert_eq!(highlight_theme_name("  "), "Lace");
    }
}

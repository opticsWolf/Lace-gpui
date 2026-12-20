#![cfg(feature = "vscode-jsonc")]

use lace_markdown::theme::import::{ImportError, from_vscode_jsonc};
use lace_markdown::theme::palette::{Color, FontStyle};

const VSC_THEME: &str = r##"{
  // VSCode colour themes are JSONC.
  "name": "Fixture Dark",
  "type": "dark",
  "colors": {
    "editor.background": "#101418",
    "editor.foreground": "#d0d6e0",
    "editor.lineHighlightBackground": "#1a2028",
    "editorLineNumber.foreground": "#606a78",
    "editorLineNumber.activeForeground": "#e0e6f0",
    "editorGutter.background": "#0c1014",
    "editorWhitespace.foreground": "#3a4450",
    "editor.selectionBackground": "#305070",
    "editorCursor.foreground": "#ffffff",
  },
  "tokenColors": [
    {
      "scope": "keyword",
      "settings": { "foreground": "#ff00aa", "fontStyle": "bold" }
    },
    {
      "scope": ["string", "string.quoted"],
      "settings": { "foreground": "#00ff00", "fontStyle": "italic" }
    },
    {
      "scope": "string.regexp",
      "settings": { "foreground": "#ff8800", "background": "#330000" }
    },
    {
      "scope": "comment",
      "settings": { "foreground": "#777777" }
    },
    {
      "scope": "keyword.operator",
      "settings": { "foreground": "#00ffff" }
    },
    {
      "scope": "punctuation.definition.tag",
      "settings": { "foreground": "#cc3333" }
    },
  ],
  "semanticTokenColors": { "variable": "#123456" }
}"##;

#[test]
fn vscode_jsonc_theme_imports_with_report() {
    let (palette, report) = from_vscode_jsonc(VSC_THEME).expect("valid JSONC fixture");
    assert_eq!(palette.editor.background, Color::rgb(0x10, 0x14, 0x18));
    assert_eq!(palette.editor.foreground, Color::rgb(0xd0, 0xd6, 0xe0));
    assert_eq!(palette.editor.active_line, Color::rgb(0x1a, 0x20, 0x28));
    assert_eq!(palette.editor.line_number, Color::rgb(0x60, 0x6a, 0x78));
    assert_eq!(palette.editor.active_line_number, Color::rgb(0xe0, 0xe6, 0xf0));
    assert_eq!(palette.editor.gutter, Color::rgb(0x0c, 0x10, 0x14));
    assert_eq!(palette.editor.invisible, Color::rgb(0x3a, 0x44, 0x50));
    assert_eq!(palette.editor.selection, Some(Color::rgb(0x30, 0x50, 0x70)));
    assert_eq!(palette.editor.caret, Some(Color::rgb(0xff, 0xff, 0xff)));

    assert_eq!(palette.syntax.keyword.foreground, Color::rgb(0xff, 0x00, 0xaa));
    assert_eq!(palette.syntax.keyword.font_weight, Some(700));
    assert_eq!(palette.syntax.operator.foreground, Color::rgb(0x00, 0xff, 0xff));
    assert_eq!(palette.syntax.string.foreground, Color::rgb(0x00, 0xff, 0x00));
    assert_eq!(palette.syntax.string.font_style, Some(FontStyle::Italic));
    assert_eq!(palette.syntax.string_escape.foreground, Color::rgb(0x00, 0xff, 0x00));
    assert_eq!(palette.syntax.string_regex.foreground, Color::rgb(0xff, 0x88, 0x00));
    assert_eq!(palette.syntax.comment.foreground, Color::rgb(0x77, 0x77, 0x77));
    assert_eq!(palette.syntax.comment_doc.foreground, Color::rgb(0x77, 0x77, 0x77));
    assert_eq!(palette.syntax.emphasis.font_style, Some(FontStyle::Italic));
    assert_eq!(palette.syntax.emphasis_strong.font_weight, Some(700));

    assert!(report
        .dropped_token_backgrounds
        .iter()
        .any(|d| d.role == "string.regex" && d.color == Color::rgb(0x33, 0, 0)));
    assert!(report
        .inferred_roles
        .iter()
        .any(|r| r.role == "comment.doc" && r.source == "comment"));
    for role in ["hint", "predictive", "primary"] {
        assert!(report.defaulted_gpui_only_roles.iter().any(|r| r == role));
    }
    assert!(report
        .warnings
        .iter()
        .any(|w| w.contains("semanticTokenColors")));
    assert!(report.warnings.iter().any(|w| w.contains("status")));
}

#[test]
fn invalid_jsonc_is_an_error_value() {
    match from_vscode_jsonc("{ not valid") {
        Err(ImportError::Parse(_)) => {}
        other => panic!("expected parse error, got {other:?}"),
    }
    match from_vscode_jsonc("[]") {
        Err(ImportError::Parse(_)) => {}
        other => panic!("expected parse error, got {other:?}"),
    }
}

#[test]
fn missing_editor_colours_get_readable_fallbacks_and_warnings() {
    let (palette, report) = from_vscode_jsonc(r#"{ "name": "Bare", "type": "light" }"#)
        .expect("minimal theme");
    assert_eq!(palette.editor.background, Color::rgb(255, 255, 255));
    assert!(palette.editor.foreground.luminance() < 0.5);
    assert!(report.warnings.iter().any(|w| w.contains("editor.background")));
    assert!(report.warnings.iter().any(|w| w.contains("tokenColors")));
}

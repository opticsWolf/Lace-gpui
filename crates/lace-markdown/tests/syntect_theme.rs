#![cfg(feature = "syntect")]

use lace_markdown::theme::import::{from_syntect_theme, from_tmtheme_str};
use lace_markdown::theme::mapping;
use lace_markdown::theme::palette::{
    Color, FontStyle, RoleStyle, SyntaxPalette, SyntaxRole,
};
use lace_markdown::theme::report::ConversionReport;
use lace_markdown::theme::syntect::{palette_to_syntect, palette_to_syntect_with_report};

fn distinct_palette() -> SyntaxPalette {
    let mut palette = SyntaxPalette::default();
    palette.editor.background = Color::rgb(0x10, 0x14, 0x1c);
    palette.editor.foreground = Color::rgb(0xd0, 0xd6, 0xe0);
    palette.editor.active_line = Color::rgb(0x1a, 0x20, 0x28);
    palette.editor.line_number = Color::rgb(0x60, 0x6a, 0x78);
    palette.editor.active_line_number = Color::rgb(0xe0, 0xe6, 0xf0);
    palette.editor.gutter = Color::rgb(0x0c, 0x10, 0x14);
    palette.editor.invisible = Color::rgb(0x3a, 0x44, 0x50);
    palette.editor.caret = Some(Color::rgb(0xff, 0xff, 0xff));
    palette.editor.selection = Some(Color::rgb(0x30, 0x50, 0x70));
    for (index, role) in SyntaxRole::ALL.into_iter().enumerate() {
        let style = RoleStyle::new(Color::rgb(
            (20 + index * 5) as u8,
            (40 + (index * 11) % 200) as u8,
            (60 + (index * 17) % 170) as u8,
        ));
        palette.syntax.set(role, style);
    }
    palette.syntax.emphasis = RoleStyle::italic(Color::rgb(0xcc, 0xcc, 0xcc));
    palette.syntax.emphasis_strong = RoleStyle::bold(Color::rgb(0xdd, 0xdd, 0xdd));
    palette.syntax.link_uri = RoleStyle::new(Color::rgb(0x88, 0xaa, 0xff))
        .with_font_style(FontStyle::Underline);
    palette
}

#[test]
fn palette_syntect_palette_preserves_supported_fields() {
    let original = distinct_palette();
    let theme = palette_to_syntect(&original);
    let (back, report) = from_syntect_theme(&theme);

    // Editor/settings fields in the mapping table.
    assert_eq!(back.editor.background, original.editor.background);
    assert_eq!(back.editor.foreground, original.editor.foreground);
    assert_eq!(back.editor.active_line, original.editor.active_line);
    assert_eq!(back.editor.line_number, original.editor.line_number);
    assert_eq!(back.editor.gutter, original.editor.gutter);
    assert_eq!(back.editor.caret, original.editor.caret);
    assert_eq!(back.editor.selection, original.editor.selection);

    for role in SyntaxRole::ALL {
        if mapping::mapping(role).gpui_only {
            continue;
        }
        let before = original.get(role);
        let after = back.get(role);
        assert_eq!(
            after.foreground,
            before.foreground,
            "role `{}` foreground did not round-trip; report: {report:?}",
            role.key()
        );
        assert_eq!(
            after.font_style,
            before.font_style,
            "role `{}` font style did not round-trip",
            role.key()
        );
        assert_eq!(
            after.font_weight,
            before.font_weight,
            "role `{}` font weight did not round-trip",
            role.key()
        );
    }

    // GPUI-only roles are defaulted and reported; status colours are derived.
    for role in ["hint", "predictive", "primary"] {
        assert!(report.defaulted_gpui_only_roles.iter().any(|r| r == role));
    }
    assert!(!report.warnings.is_empty());
    assert!(report.dropped_token_backgrounds.is_empty());
}

#[test]
fn collapsed_weights_and_token_backgrounds_are_reported() {
    let mut palette = SyntaxPalette::default();
    palette.syntax.keyword =
        RoleStyle::new(Color::rgb(1, 2, 3)).with_font_weight(600);
    let (theme, report) = palette_to_syntect_with_report(&palette);
    assert!(report
        .weights_collapsed_to_bold
        .iter()
        .any(|w| w.role == "keyword" && w.original_weight == 600 && w.bold));

    // Add a token background to a Syntect theme directly, then import it.
    let mut with_background = theme;
    for item in &mut with_background.scopes {
        if item
            .scope
            .selectors
            .iter()
            .any(|sel| sel.path.to_string().trim() == "string.quoted")
        {
            item.style.background = Some(::syntect::highlighting::Color {
                r: 0x33,
                g: 0x00,
                b: 0x00,
                a: 0xff,
            });
        }
    }
    let (back, import_report) = from_syntect_theme(&with_background);
    assert_eq!(
        back.syntax.string.foreground,
        palette.syntax.string.foreground
    );
    assert!(
        import_report
            .dropped_token_backgrounds
            .iter()
            .any(|d| d.role == "string" && d.color == Color::rgb(0x33, 0, 0)),
        "{import_report:?}"
    );
    assert!(import_report
        .defaulted_gpui_only_roles
        .iter()
        .any(|r| r == "hint"));
}

#[test]
fn missing_scopes_infer_through_documented_fallbacks() {
    let theme = ::syntect::highlighting::Theme {
        name: Some("Fallbacks".into()),
        author: None,
        settings: ::syntect::highlighting::ThemeSettings {
            background: Some(::syntect::highlighting::Color {
                r: 16,
                g: 16,
                b: 16,
                a: 255,
            }),
            foreground: Some(::syntect::highlighting::Color {
                r: 220,
                g: 220,
                b: 220,
                a: 255,
            }),
            ..Default::default()
        },
        scopes: vec![
            ::syntect::highlighting::ThemeItem {
                scope: "comment".parse().unwrap(),
                style: ::syntect::highlighting::StyleModifier {
                    foreground: Some(::syntect::highlighting::Color {
                        r: 120,
                        g: 120,
                        b: 120,
                        a: 255,
                    }),
                    ..Default::default()
                },
            },
            ::syntect::highlighting::ThemeItem {
                scope: "string".parse().unwrap(),
                style: ::syntect::highlighting::StyleModifier {
                    foreground: Some(::syntect::highlighting::Color {
                        r: 0,
                        g: 200,
                        b: 0,
                        a: 255,
                    }),
                    ..Default::default()
                },
            },
        ],
    };
    let (palette, report) = from_syntect_theme(&theme);
    assert_eq!(palette.syntax.comment_doc.foreground, Color::rgb(120, 120, 120));
    assert_eq!(palette.syntax.string_escape.foreground, Color::rgb(0, 200, 0));
    assert_eq!(palette.syntax.string_regex.foreground, Color::rgb(0, 200, 0));
    assert_eq!(palette.syntax.emphasis.font_style, Some(FontStyle::Italic));
    assert_eq!(palette.syntax.emphasis_strong.font_weight, Some(700));
    assert!(report
        .inferred_roles
        .iter()
        .any(|r| r.role == "comment.doc" && r.source == "comment"));
    assert!(report
        .inferred_roles
        .iter()
        .any(|r| r.role == "string.regex" && r.source == "string"));
    let _: ConversionReport = report;
}

const TM_THEME: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>name</key><string>Fixture</string>
  <key>settings</key>
  <array>
    <dict>
      <key>settings</key>
      <dict>
        <key>background</key><string>#101418</string>
        <key>foreground</key><string>#d0d6e0</string>
        <key>lineHighlight</key><string>#1a2028</string>
        <key>gutter</key><string>#0c1014</string>
        <key>gutterForeground</key><string>#606a78</string>
        <key>selection</key><string>#305070</string>
        <key>caret</key><string>#ffffff</string>
      </dict>
    </dict>
    <dict>
      <key>name</key><string>Keyword</string>
      <key>scope</key><string>keyword</string>
      <key>settings</key>
      <dict>
        <key>foreground</key><string>#ff00aa</string>
        <key>fontStyle</key><string>bold</string>
      </dict>
    </dict>
    <dict>
      <key>name</key><string>String</string>
      <key>scope</key><string>string</string>
      <key>settings</key>
      <dict>
        <key>foreground</key><string>#00ff00</string>
        <key>fontStyle</key><string>italic</string>
      </dict>
    </dict>
    <dict>
      <key>name</key><string>Comment</string>
      <key>scope</key><string>comment</string>
      <key>settings</key>
      <dict>
        <key>foreground</key><string>#777777</string>
      </dict>
    </dict>
    <dict>
      <key>name</key><string>Operator</string>
      <key>scope</key><string>keyword.operator</string>
      <key>settings</key>
      <dict>
        <key>foreground</key><string>#00ffff</string>
      </dict>
    </dict>
    <dict>
      <key>name</key><string>Regex</string>
      <key>scope</key><string>string.regexp</string>
      <key>settings</key>
      <dict>
        <key>foreground</key><string>#ff8800</string>
        <key>background</key><string>#330000</string>
      </dict>
    </dict>
  </array>
</dict>
</plist>
"##;

#[test]
fn tmtheme_xml_imports_through_syntect_reader() {
    let (palette, report) = from_tmtheme_str(TM_THEME).expect("valid tmTheme fixture");
    assert_eq!(palette.editor.background, Color::rgb(0x10, 0x14, 0x18));
    assert_eq!(palette.editor.foreground, Color::rgb(0xd0, 0xd6, 0xe0));
    assert_eq!(palette.editor.active_line, Color::rgb(0x1a, 0x20, 0x28));
    assert_eq!(palette.editor.line_number, Color::rgb(0x60, 0x6a, 0x78));
    assert_eq!(palette.editor.gutter, Color::rgb(0x0c, 0x10, 0x14));
    assert_eq!(palette.editor.selection, Some(Color::rgb(0x30, 0x50, 0x70)));
    assert_eq!(palette.editor.caret, Some(Color::rgb(0xff, 0xff, 0xff)));

    assert_eq!(palette.syntax.keyword.foreground, Color::rgb(0xff, 0x00, 0xaa));
    assert_eq!(palette.syntax.keyword.font_weight, Some(700));
    assert_eq!(palette.syntax.operator.foreground, Color::rgb(0x00, 0xff, 0xff));
    assert_eq!(palette.syntax.string.foreground, Color::rgb(0x00, 0xff, 0x00));
    assert_eq!(palette.syntax.string.font_style, Some(FontStyle::Italic));
    assert_eq!(palette.syntax.string_regex.foreground, Color::rgb(0xff, 0x88, 0x00));
    assert_eq!(palette.syntax.comment.foreground, Color::rgb(0x77, 0x77, 0x77));
    assert_eq!(palette.syntax.comment_doc.foreground, Color::rgb(0x77, 0x77, 0x77));

    assert!(report
        .dropped_token_backgrounds
        .iter()
        .any(|d| d.role == "string.regex" && d.color == Color::rgb(0x33, 0, 0)));
    assert!(report
        .inferred_roles
        .iter()
        .any(|r| r.role == "comment.doc" && r.source == "comment"));
    assert!(report
        .defaulted_gpui_only_roles
        .iter()
        .any(|r| r == "primary"));
}

#[test]
fn malformed_tmtheme_is_an_error_value() {
    assert!(from_tmtheme_str("<plist>not a theme").is_err());
}

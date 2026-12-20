use lace_markdown::theme::palette::{Color, FontStyle, RoleStyle, SyntaxPalette};
use lace_markdown::theme::zed::{
    Appearance, HighlightTheme, highlight_theme_from_json_value, palette_from_json_value,
    palette_from_json_str, palette_to_json_string, palette_to_json_value,
};

fn palette() -> SyntaxPalette {
    let mut palette = SyntaxPalette::default();
    palette.editor.background = Color::rgb(0x10, 0x14, 0x1c);
    palette.editor.foreground = Color::rgb(0xd0, 0xd6, 0xe0);
    palette.syntax.keyword = RoleStyle::new(Color::rgb(0x88, 0xaa, 0xff));
    palette.syntax.string = RoleStyle::new(Color::rgb(0x98, 0xc3, 0x79));
    palette.syntax.comment = RoleStyle::new(Color::rgb(0x85, 0x8c, 0x9e));
    palette.syntax.emphasis = RoleStyle::italic(Color::rgb(0xd0, 0xd6, 0xe0));
    palette.syntax.emphasis_strong = RoleStyle::bold(Color::rgb(0xd0, 0xd6, 0xe0));
    palette
}

#[test]
fn json_round_trip_through_strings() {
    let original = palette();
    let json = palette_to_json_string(&original, "Lace fixture", Appearance::Dark).unwrap();
    let back = palette_from_json_str(&json).unwrap();
    assert_eq!(back.editor.background, original.editor.background);
    assert_eq!(back.status, original.status);
    assert_eq!(back.syntax, original.syntax);
}

#[test]
fn highlight_theme_model_round_trip_is_lossless() {
    let model = HighlightTheme::from_palette(&palette(), "Lace fixture", Appearance::Light);
    let value = model.to_json_value();
    let parsed = highlight_theme_from_json_value(&value).unwrap();
    assert_eq!(parsed, model);
    assert_eq!(parsed.appearance, Appearance::Light);
    assert_eq!(parsed.style.syntax.keyword.unwrap().color, Some(Color::rgb(0x88, 0xaa, 0xff)));
    assert_eq!(parsed.style.syntax.emphasis.unwrap().font_style, Some(FontStyle::Italic));
    assert_eq!(parsed.style.syntax.emphasis_strong.unwrap().font_weight, Some(700));
}

#[test]
fn json_has_gpui_schema_name() {
    let value = palette_to_json_value(&palette(), "Lace fixture", Appearance::Dark);
    assert_eq!(value["appearance"], "dark");
    assert!(value["style"]["editor.background"].is_string());
    assert!(value["style"]["syntax"]["text.code.span"].is_object());
    assert!(value["style"]["syntax"]["string.special.symbol"].is_object());
    assert!(value["style"]["syntax"]["punctuation.list_marker"].is_object());
    assert_eq!(value["style"]["syntax"]["keyword"]["color"], "#88aaff");
}

#[test]
fn unknown_fields_are_ignored_like_zed_themes() {
    let value = serde_json::json!({
        "name": "Zed-ish",
        "appearance": "dark",
        "style": {
            "editor.background": "#000000",
            "editor.foreground": "#ffffff",
            "players": [],
            "syntax": {
                "keyword": { "color": "#ff0000", "font_style": "italic" }
            }
        }
    });
    let palette = palette_from_json_value(&value).unwrap();
    assert_eq!(palette.syntax.keyword.foreground, Color::rgb(255, 0, 0));
    assert_eq!(palette.syntax.keyword.font_style, Some(FontStyle::Italic));
}

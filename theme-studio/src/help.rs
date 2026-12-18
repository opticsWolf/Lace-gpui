//! Plain-language tooltip copy for every setting in the Studio editor.
//!
//! `Setting` is the single table for fixed editor rows; the override-role,
//! unsupported-role and colour-key helpers cover the rows built from Lace's
//! runtime tables. The wording follows the doc comments in `src/engine.rs`,
//! `src/overrides.rs`, `src/geometry.rs`, `lace-widgets/src/style/mod.rs`
//! and `theme-studio/src/doc.rs`.

macro_rules! settings {
    ($( $variant:ident => $key:literal, $text:literal; )*) => {
        /// One editable fixed setting in the theming pane.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Setting {
            $( $variant, )*
        }

        impl Setting {
            /// Every setting, so the coverage test can walk the whole editor.
            #[cfg(test)]
            pub const ALL: &'static [Setting] = &[ $( Setting::$variant, )* ];

            /// Stable identifier, used as the setting's table key.
            #[cfg(test)]
            pub fn key(self) -> &'static str {
                match self {
                    $( Setting::$variant => $key, )*
                }
            }

            /// The 1–2 sentence tooltip shown when the row is hovered.
            pub fn text(self) -> &'static str {
                match self {
                    $( Setting::$variant => $text, )*
                }
            }
        }
    };
}

settings! {
    // -- Base theme ---------------------------------------------------------
    BaseFrom => "base.from",
        "Pick the built-in Lace preset the theme starts from; changing it replaces the ThemeSpec fields and clears role overrides.";
    BaseRevert => "base.revert",
        "Restore every ThemeSpec field and clear all role overrides, returning to the selected base preset.";
    BaseResetAll => "base.reset_all",
        "Reset everything: the ThemeSpec, overrides, LaceStyle knobs and app profile return to the current base preset's defaults.";

    // -- Palette: seeds -----------------------------------------------------
    PaletteBase => "palette.base",
        "Canvas colour behind the window, dock gaps and split seams; Lace derives the panel, borders and other surfaces from it.";
    PaletteAccent => "palette.accent",
        "Primary accent for checked and focused controls, selection, progress fills and links; checked for UI contrast on the canvas and tab strip.";
    PaletteText => "palette.text",
        "Primary body text on the canvas and derived surfaces; Lace lifts it to meet the theme's text contrast floor.";

    // -- Palette: optional colours -----------------------------------------
    PaletteSurface => "palette.surface",
        "Optional inner content-area background (the dock panel); untick to let Lace derive it by stepping off base with Depth.";
    PaletteBorder => "palette.border",
        "Optional structural border and divider colour; untick to derive a neutral border off the surface or base.";
    PaletteFocusBorder => "palette.focus_border",
        "Optional keyboard focus outline; untick to follow the structural border, or a step off the accent when no border is set.";
    PaletteTitleBg => "palette.title_bg",
        "Explicit tab and title-bar background, overriding the derived step off the panel selected by Title mode.";
    PaletteTooltipBg => "palette.tooltip_bg",
        "Tooltip and popover background; untick to derive a distinct step off the panel using Depth.";
    PaletteTooltipText => "palette.tooltip_text",
        "Text drawn on tooltips and popovers; untick to use the main text colour.";
    PaletteSuccess => "palette.success",
        "Green success colour for success tones, alerts and badges; untick to use the built-in light/dark default.";
    PaletteWarning => "palette.warning",
        "Amber warning colour for warning tones and alerts; untick to use the built-in light/dark default.";
    PaletteError => "palette.error",
        "Red error/danger colour for error tones, danger buttons, alerts and the bearish chart series; untick to use the default.";
    PaletteInfo => "palette.info",
        "Blue information colour for info tones and alerts; untick to use the built-in light/dark default.";
    PaletteSidebarTabBorder => "palette.sidebar_tab_border",
        "Sidebar-tab outline for inactive tabs; untick to follow the structural border.";
    PaletteSidebarTabBorderActive => "palette.sidebar_tab_border_active",
        "Sidebar-tab outline for the active tab; untick to follow the accent.";
    PaletteSidebarTabBorderHover => "palette.sidebar_tab_border_hover",
        "Sidebar-tab outline for hovered tabs; untick to keep the inactive outline.";
    PaletteTitleRuleFocus => "palette.title_rule_focus",
        "Colour of the title rule while its group holds keyboard focus; untick to follow the focus border.";
    PaletteTabOutlineColor => "palette.tab_outline_color",
        "Outline colour of inactive dock tabs; untick to follow the structural border. A transparent value outlines only the active tab.";
    PaletteTabOutlineActive => "palette.tab_outline_active",
        "Outline colour of the active dock tab; untick to follow the accent.";
    PaletteTabOutlineUnfocused => "palette.tab_outline_unfocused",
        "Outline of the active tab while its group is unfocused, replacing Tab dimming; untick to keep the normal dimmed behaviour.";
    PaletteReset => "palette.reset",
        "Reset only the ThemeSpec seed and optional colours to the selected base preset's values.";

    // -- ThemeSpec derivation ----------------------------------------------
    SpecIsLight => "spec.is_light",
        "Force the theme to derive as light or dark, or let Auto decide from the base colour's OKLCH lightness.";
    SpecContrast => "spec.contrast",
        "WCAG contrast floor for text and UI tokens (Low, Normal or High); colours that already pass are left alone.";
    SpecDepth => "spec.depth",
        "How far derived surfaces (panel, borders, title, tooltip, inputs, buttons) step off each other: Flat, Subtle or Raised.";
    SpecSelection => "spec.selection",
        "Selected items use a solid accent fill, or Tint: an accent wash over the input fill that keeps the normal text colour.";
    SpecScrollbar => "spec.scrollbar",
        "Scrollbar look: Thin (8 px, no steps), Expanding (14 px lane, slim handle that grows) or Fusion (always-visible); also selects the gpui-kit scrollbar mode.";
    SpecTitleMode => "spec.title_mode",
        "Whether the title strip and dock tab-bar background is derived darker or lighter than the panel.";
    SpecHoverMode => "spec.hover_mode",
        "Direction hover fills move relative to their container; Darker is the quieter choice (0.7x the lightness step).";
    SpecTabIndicator => "spec.tab_indicator",
        "Where the active tab's accent bar sits: None, along the Top edge, or along the Bottom edge.";
    SpecSidebarTabFlat => "spec.sidebar_tab_flat",
        "Which corners of a sidebar tab stay square: All, None, Outward (window edge) or Inward (content side).";
    SpecKeepTint => "spec.keep_tint",
        "Derived active text keeps the theme's hue and stops short of pure white or black; turn off for palettes like midnight that want pure white.";
    SpecTabDimming => "spec.tab_dimming",
        "While a group lacks keyboard focus, fade its active tab outline and bar halfway into the tab and dim its label.";
    SpecBorderBelowTitle => "spec.border_below_title",
        "Extend the group frame under the tab strip so it continues the active tab outline; the strip's rule becomes its top edge.";
    SpecResetTheme => "spec.reset_theme",
        "Reset every ThemeSpec field (colours, derivation switches and geometry) to the base preset, leaving overrides, LaceStyle knobs and app profile alone.";

    // -- Style / geometry: ThemeSpec geometry ------------------------------
    SpecControlRadius => "spec.control_radius",
        "Corner radius shared by controls (buttons, fields, combos, tabs) in px, 0–24; also the default for button and frame radii.";
    SpecButtonRadius => "spec.button_radius",
        "Optional button corner radius in px, 0–24; untick to follow the control radius.";
    SpecFrameRadius => "spec.frame_radius",
        "Optional frame corner radius in px, 0–24 for group boxes, item views and text edits; untick to follow the control radius.";
    SpecCornerRadius => "spec.corner_radius",
        "Corner radius of dock-area cards in px, 0–24; popup corners blend a third of the way toward it.";
    SpecTabRadius => "spec.tab_radius",
        "Corner radius of dock tabs in px, 0–24; the corners away from the pane are rounded.";
    SpecBorderWidth => "spec.border_width",
        "Width in px of the dock-area outline around cards, 0–6; Lace paints it in the structural border colour.";
    SpecOutlineStrength => "spec.outline_strength",
        "Share of the text colour mixed over a control's fill for its 1 px outline, 0–1; at or below 0.1 outlines use the low contrast floor.";
    SpecFocusWidth => "spec.focus_width",
        "Pen width of the keyboard focus ring in px, 0–8; 0 hides the ring.";
    SpecTitleHeight => "spec.title_height",
        "Height of a dock title bar and tab strip in px, 16–60.";
    SpecTitleRule => "spec.title_rule",
        "Width of the rule along the bottom of a dock tab strip in px, 0–6; 0 removes it.";
    SpecTabOutline => "spec.tab_outline",
        "Width of the outline around each dock tab in px, 0–6; 0 removes it.";
    SpecTabIndicatorWidth => "spec.tab_indicator_width",
        "Thickness of the active-tab accent bar in px, 0–6; visible only when Tab indicator is Top or Bottom.";
    SpecSidebarTabOutline => "spec.sidebar_tab_outline",
        "Outline width of sidebar tabs in px, 0–6; 0 keeps the classic flat rail with a 3 px indicator.";

    // -- Style / geometry: LaceStyle knobs ---------------------------------
    StyleFontScale => "style.font_scale",
        "Central font scale shared by LaceStyle and gpui-kit's rem, 0.75–2.0; scales font sizes and the control height together.";
    StyleControlHeight => "style.control_height",
        "Height of a one-line control (button, field, combo) in px at scale 1, 16–48; the font scale multiplies it.";
    StyleSplitterLength => "style.splitter_length",
        "Length of a splitter handle's grip in px, 10–150.";
    StyleScrollbarWidth => "style.scrollbar_width",
        "Width a scrollbar reserves and its hovered thickness in px, 6–24.";
    StyleScrollbarRest => "style.scrollbar_rest",
        "Handle thickness of an expanding scrollbar at rest in px, 1–10; it grows on hover.";
    StyleScrollbarGrowMs => "style.scrollbar_grow_ms",
        "Time an expanding scrollbar handle takes to grow or shrink in ms, 0–1000; 0 snaps.";
    StyleShadowStrength => "style.shadow_strength",
        "Opacity of every shadow (buttons, popups, menus, tooltips), as a multiplier; 0 removes them, 1 is the default.";
    StyleShadowBlur => "style.shadow_blur",
        "Blur radius of every shadow, as a multiplier; higher is softer and wider, 1 is the default.";
    StylePopupShadow => "style.popup_shadow",
        "Extra opacity for the popup panel shadow only (menus, combo lists), on top of the global shadow strength. The look adds its own factor on top: 0.8× in the standard look, 1.8× in the modern look.";
    StyleFieldOutline => "style.field_outline",
        "Whether fields and views draw their 1 px outline; off leaves them flat against the surface.";
    StyleScrollbarOverlay => "style.scrollbar_overlay",
        "Whether item views overlay their scrollbars on the content, keeping only the slim resting width free instead of reserving the full lane.";
    StyleReset => "style.reset",
        "Reset LaceStyle knobs and the theme's radii, borders, focus width, title and tab geometry to the base preset's defaults.";

    // -- Role overrides -----------------------------------------------------
    OverridesReset => "overrides.reset",
        "Clear every role override and return to the theme's derived colours.";

    // -- App profile --------------------------------------------------------
    AppModernLook => "app.modern_look",
        "Toggle Lace's optional modern look: slightly stronger text and border contrast, a touch more vibrant accents, a light sheen on raised controls and soft shadows and focus glows.";
    AppPillTabs => "app.pill_tabs",
        "Draw dock tab bars, sidebar rail buttons and LaceStyle tab bars as separate rounded pills: the same tab-bar height and rail-tab size as normal, a small gap, the active tab filled and outlined in the active-tab colour, inactive pills outlined in the tab-line colour until hovered. Independent of the modern look.";
    AppPillRadius => "app.pill_radius",
        "Optional pill corner radius in px, 0–24; untick to follow the theme's own tab/control radius. Values at least half the pill height give fully round ends.";
    AppWidgetStyle => "app.widget_style",
        "How gpui-kit's stock widgets are painted: Theme only uses the plain palette, while Lace style (LaceBase) adds Lace's flat outlines, state steps, focus ring, scrollbar and slider mixes plus a shallow depth pass.";
    AppDockPreset => "app.dock_preset",
        "Dock geometry preset: Flagship (gapped, outlined cards with the theme's large radius), Minimal (square panels with a tighter gap) or Stock (gpui-kit's default).";
    AppDockGap => "app.dock_gap",
        "Gap between panels and dock regions in px, 0–24; untick to follow the selected dock preset.";
    AppDockGapOuter => "app.dock_gap_outer",
        "Inset around the whole dock area, between the outer panels and the window edge, in px, 0–24; untick to follow the preset.";
    AppDockPanelRadius => "app.dock_panel_radius",
        "Corner radius shared by a dock group's body and tab bar in px, 0–24; untick to follow the preset.";
    AppSidebarFocus => "app.sidebar_focus",
        "What a sidebar does with keyboard focus when it opens: take focus and restore it on close, take focus only, or leave focus where it was.";
    AppResetProfile => "app.reset_profile",
        "Reset modern look, pill tabs and radius, gpui-kit widget style, dock preset/geometry and sidebar focus to their defaults.";
}

/// Every `ThemeSpec` colour field name, matching `doc::spec_colour`.
#[cfg(test)]
pub const SPEC_COLOUR_KEYS: &[&str] = &[
    "base",
    "accent",
    "text",
    "surface",
    "border",
    "focus_border",
    "title_bg",
    "tooltip_bg",
    "tooltip_text",
    "success",
    "warning",
    "error",
    "info",
    "sidebar_tab_border",
    "sidebar_tab_border_active",
    "sidebar_tab_border_hover",
    "title_rule_focus",
    "tab_outline_color",
    "tab_outline_active",
    "tab_outline_unfocused",
];

/// The tooltip setting for a `ThemeSpec` colour field name.
pub fn spec_colour(key: &str) -> Option<Setting> {
    Some(match key {
        "base" => Setting::PaletteBase,
        "accent" => Setting::PaletteAccent,
        "text" => Setting::PaletteText,
        "surface" => Setting::PaletteSurface,
        "border" => Setting::PaletteBorder,
        "focus_border" => Setting::PaletteFocusBorder,
        "title_bg" => Setting::PaletteTitleBg,
        "tooltip_bg" => Setting::PaletteTooltipBg,
        "tooltip_text" => Setting::PaletteTooltipText,
        "success" => Setting::PaletteSuccess,
        "warning" => Setting::PaletteWarning,
        "error" => Setting::PaletteError,
        "info" => Setting::PaletteInfo,
        "sidebar_tab_border" => Setting::PaletteSidebarTabBorder,
        "sidebar_tab_border_active" => Setting::PaletteSidebarTabBorderActive,
        "sidebar_tab_border_hover" => Setting::PaletteSidebarTabBorderHover,
        "title_rule_focus" => Setting::PaletteTitleRuleFocus,
        "tab_outline_color" => Setting::PaletteTabOutlineColor,
        "tab_outline_active" => Setting::PaletteTabOutlineActive,
        "tab_outline_unfocused" => Setting::PaletteTabOutlineUnfocused,
        _ => return None,
    })
}

/// Tooltip copy for one overridable role (`doc::OVERRIDABLE_ROLES`).
pub const ROLE_TIPS: &[(&str, &str)] = &[
    (
        "background",
        "Canvas background behind the window and dock gaps; published as-is, with downstream derived roles still following their own rules.",
    ),
    (
        "foreground",
        "Primary text on the canvas and panel; checked against the text contrast floor on both surfaces.",
    ),
    (
        "muted_foreground",
        "Muted/secondary text for dock tabs, sidebars and table headers; checked against the panel's muted-text floor.",
    ),
    (
        "tab_active_foreground",
        "Active tab, title-bar and sidebar-primary text; checked against the panel's text floor.",
    ),
    (
        "accent",
        "Accent fill and highlight for primary buttons, progress, slider thumbs and active borders; checked for UI contrast on the canvas and tab strip.",
    ),
    (
        "accent_foreground",
        "Text and icons drawn on the accent fill; checked against the selection fill's on-accent floor.",
    ),
    (
        "border",
        "Structural borders, dividers, scrollbar thumbs and table row edges; checked against the panel's border floor.",
    ),
    (
        "ring",
        "Keyboard focus ring and drag border; checked against the canvas's UI floor.",
    ),
    (
        "secondary",
        "Raised and secondary button fill; checked for surface separation from the panel.",
    ),
    (
        "tab_bar",
        "Title strip, tab-bar, list-head and table-head fill; checked for surface separation from the panel.",
    ),
    (
        "tab_active",
        "Panel body fill behind content; checked for surface separation from the canvas.",
    ),
    (
        "popover",
        "Tooltip and popover fill; checked for surface separation from the panel.",
    ),
    (
        "popover_foreground",
        "Tooltip and popover text; checked against the popover fill's text floor.",
    ),
    (
        "danger",
        "Danger/error status colour for danger buttons, alerts and error indicators; checked for status visibility on the canvas and panel.",
    ),
    (
        "warning",
        "Warning status colour for warning buttons and alerts; checked for status visibility on the canvas and panel.",
    ),
    (
        "success",
        "Success status colour for success buttons, tags and alerts; checked for status visibility on the canvas and panel.",
    ),
    (
        "info",
        "Information status colour for info buttons, tags and alerts; checked for status visibility on the canvas and panel.",
    ),
    (
        "chart_bearish",
        "Bearish chart series colour; lands on the error token and gets the same status visibility check.",
    ),
    (
        "selection",
        "Selection fill for selected rows and drop targets; published as-is with no contrast check.",
    ),
    (
        "skeleton",
        "Mid tone used by skeletons, slider tracks and switch fills; published as-is.",
    ),
    (
        "sidebar",
        "Sidebar rail background; published as-is.",
    ),
    (
        "list_even",
        "Alternating (zebra) row fill in lists, tables and trees; published as-is.",
    ),
];

/// Tooltip copy for a role override, if the role is overridable.
pub fn role_text(role: &str) -> Option<&'static str> {
    ROLE_TIPS
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, text)| *text)
}

/// Tooltip copy for a role Lace refuses to override (`overrides::UNSUPPORTED`).
pub const UNSUPPORTED_TIPS: &[(&str, &str)] = &[
    (
        "input",
        "Not overridable: Lace derives the control edge from the input fill, so a pinned value would be overwritten; override secondary or border instead.",
    ),
    (
        "list_active",
        "Not overridable: a selection wash derived from the accent; override accent or selection instead.",
    ),
    (
        "table_active",
        "Not overridable: a selection wash derived from the accent; override accent or selection instead.",
    ),
    (
        "table_head",
        "Not overridable: follows the title strip; override tab_bar instead.",
    ),
    (
        "tab_bar_segmented",
        "Not overridable: follows the title strip; override tab_bar instead.",
    ),
];

/// Tooltip copy for a role Lace refuses to override.
pub fn unsupported_text(role: &str) -> Option<&'static str> {
    UNSUPPORTED_TIPS
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, text)| *text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc;

    #[test]
    fn every_editor_setting_has_a_non_empty_tooltip() {
        let mut keys = std::collections::BTreeSet::new();
        for &setting in Setting::ALL {
            let key = setting.key();
            let text = setting.text();
            assert!(!key.trim().is_empty(), "setting key is empty");
            assert!(keys.insert(key), "duplicate setting key `{key}`");
            assert!(
                !text.trim().is_empty(),
                "tooltip for `{key}` is empty"
            );
            assert_eq!(text, text.trim(), "tooltip for `{key}` has loose whitespace");
        }
    }

    #[test]
    fn every_theme_spec_colour_key_has_a_tooltip() {
        for &key in SPEC_COLOUR_KEYS {
            let setting = spec_colour(key).unwrap_or_else(|| panic!("no tooltip mapping for `{key}`"));
            assert!(
                !setting.text().trim().is_empty(),
                "tooltip for colour `{key}` is empty"
            );
        }
    }

    #[test]
    fn every_override_role_has_a_non_empty_tooltip() {
        for &(role, _) in doc::OVERRIDABLE_ROLES {
            let text = role_text(role).unwrap_or_else(|| panic!("no tooltip for override role `{role}`"));
            assert!(!text.trim().is_empty(), "tooltip for role `{role}` is empty");
            assert_eq!(text, text.trim(), "tooltip for role `{role}` has loose whitespace");
        }
    }

    #[test]
    fn every_unsupported_role_explains_why_in_its_tooltip() {
        for &(role, why) in lace_gpui::overrides::UNSUPPORTED {
            let text =
                unsupported_text(role).unwrap_or_else(|| panic!("no tooltip for unsupported role `{role}`"));
            assert!(!text.trim().is_empty(), "tooltip for unsupported role `{role}` is empty");
            assert!(
                text.contains("Not overridable"),
                "tooltip for unsupported role `{role}` should say why it cannot be overridden"
            );
            assert!(!why.trim().is_empty(), "UNSUPPORTED has no reason for `{role}`");
        }
    }
}

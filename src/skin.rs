//! The bridge onto gpui-kit: [`apply`] paints a running app with Lace's
//! tokens, [`apply_base`] adds
//! [`BaseStyle`](crate::base_style::BaseStyle) — LaceStyle's flat widget
//! rules — on top.
//!
//! Everything in here is feature-gated (`gpui-kit`); the colour core and the
//! engine never pull a dependency. The mapping starts from gpui-kit's own
//! `ThemeColor` — fields Lace doesn't model keep whatever value the
//! initialized theme already had — so a Lace theme over gpui-kit reads as
//! Lace's palette wearing gpui's widgets.

use gpui_kit::base::ScrollbarMode;
use gpui_kit::component::dock::PanelStyle;
use gpui_kit::component::theme::{Theme, ThemeTokens};
use gpui_kit::gpui::{px, rgba, App, Global, Hsla, Pixels};

use crate::base_style::INDICATOR_FLOOR_SCALE;
use crate::color::{self, Rgba as Lace};
use crate::contrast::{contrast_target, Role};
use crate::engine::{depth_steps, Contrast, Scrollbar, ThemeSpec, Tokens};

/// sRGB `[r, g, b, a]` -> gpui `Hsla`.
pub fn hsla(c: Lace) -> Hsla {
    Hsla::from(rgba(u32::from_be_bytes(c)))
}

/// Lace's drop overlay: the frame and lit target in `overlay_frame`, the
/// drop region in `overlay_color`. Lace paints that fill at its own alpha
/// (64/255 by default); an opaque token is thinned to the same, so the
/// panes under a drop always show through.
pub fn drop_overlay_style(t: &Tokens) -> crate::floating::DropOverlayStyle {
    let mut fill = hsla(t.overlay_color);
    if fill.a > 0.6 {
        fill.a = 64. / 255.;
    }
    crate::floating::DropOverlayStyle {
        frame: hsla(t.overlay_frame),
        fill,
        cell: hsla(t.overlay_background),
        glyph: hsla(t.overlay_arrow),
    }
}

/// A hover/active shade of `c`, one button step off it toward contrast.
fn shade(c: Lace) -> Lace {
    color::step_contrast(c, depth_steps::BUTTON[1])
}

/// Readable text on a status fill.
fn on_status(c: Lace) -> Lace {
    color::on_color(c, [color::WHITE, color::BLACK], 4.5)
}

/// Map every [`Tokens`] colour gpui-kit can name onto `colors`. Fields the
/// engine doesn't model are left as they are.
pub fn apply_to_theme_color(colors: &mut gpui_kit::component::theme::ThemeColor, t: &Tokens) {
    // --- core surfaces ---
    colors.background = hsla(t.canvas_bg);
    colors.foreground = hsla(t.text);
    colors.border = hsla(t.border_color);
    colors.window_border = hsla(t.border_color);
    colors.accent = hsla(t.accent_color);
    colors.accent_foreground = hsla(t.highlighted_text);
    colors.ring = hsla(t.focus_border_color);
    colors.caret = hsla(t.text);
    colors.drag_border = hsla(t.focus_border_color);
    colors.overlay = hsla(t.overlay_background);
    colors.drop_target = hsla(t.highlight);

    // --- text ---
    colors.muted_foreground = hsla(t.text_muted);

    // --- fills ---
    colors.secondary = hsla(t.button_bg);
    colors.secondary_hover = hsla(t.btn_hover_panel);
    colors.secondary_active = hsla(t.button_bg);
    colors.secondary_foreground = hsla(t.text);
    colors.muted = hsla(t.color_mid);
    colors.skeleton = hsla(t.color_mid);
    colors.progress_bar = hsla(t.accent_color);

    // --- primary (the accent button) ---
    colors.primary = hsla(t.accent_color);
    colors.primary_hover = hsla(t.accent_bright);
    colors.primary_active = hsla(t.accent_bright);
    colors.primary_foreground = hsla(t.highlighted_text);
    colors.button_primary = hsla(t.accent_color);
    colors.button_primary_hover = hsla(t.accent_bright);
    colors.button_primary_active = hsla(t.accent_bright);
    colors.button_primary_foreground = hsla(t.highlighted_text);

    // --- secondary button ---
    colors.button = hsla(t.button_bg);
    colors.button_hover = hsla(t.btn_hover_panel);
    colors.button_active = hsla(t.button_bg);
    colors.button_foreground = hsla(t.text);
    colors.button_secondary = hsla(t.button_bg);
    colors.button_secondary_hover = hsla(t.btn_hover_panel);
    colors.button_secondary_active = hsla(t.button_bg);
    colors.button_secondary_foreground = hsla(t.text);

    // --- status colours and their buttons ---
    let status = [
        (
            t.error,
            &mut colors.danger,
            &mut colors.danger_foreground,
            &mut colors.danger_hover,
            &mut colors.danger_active,
        ),
        (
            t.warning,
            &mut colors.warning,
            &mut colors.warning_foreground,
            &mut colors.warning_hover,
            &mut colors.warning_active,
        ),
        (
            t.success,
            &mut colors.success,
            &mut colors.success_foreground,
            &mut colors.success_hover,
            &mut colors.success_active,
        ),
        (
            t.info,
            &mut colors.info,
            &mut colors.info_foreground,
            &mut colors.info_hover,
            &mut colors.info_active,
        ),
    ];
    for (base, fill, fg, hover, active) in status {
        *fill = hsla(base);
        *fg = hsla(on_status(base));
        *hover = hsla(shade(base));
        *active = hsla(shade(base));
    }
    let buttons = [
        (
            t.error,
            &mut colors.button_danger,
            &mut colors.button_danger_foreground,
            &mut colors.button_danger_hover,
            &mut colors.button_danger_active,
        ),
        (
            t.warning,
            &mut colors.button_warning,
            &mut colors.button_warning_foreground,
            &mut colors.button_warning_hover,
            &mut colors.button_warning_active,
        ),
        (
            t.success,
            &mut colors.button_success,
            &mut colors.button_success_foreground,
            &mut colors.button_success_hover,
            &mut colors.button_success_active,
        ),
        (
            t.info,
            &mut colors.button_info,
            &mut colors.button_info_foreground,
            &mut colors.button_info_hover,
            &mut colors.button_info_active,
        ),
    ];
    for (base, fill, fg, hover, active) in buttons {
        *fill = hsla(base);
        *fg = hsla(on_status(base));
        *hover = hsla(shade(base));
        *active = hsla(shade(base));
    }

    // --- links ---
    colors.link = hsla(t.accent_color);
    colors.link_hover = hsla(t.accent_bright);
    colors.link_active = hsla(t.accent_bright);

    // --- input ---
    colors.input = hsla(t.border_color);
    colors.selection = hsla(t.highlight);

    // --- tabs: Lace's tab strip *is* the title strip ---
    colors.tab_bar = hsla(t.tab_bg_normal);
    colors.tab_bar_segmented = hsla(t.tab_bg_normal);
    colors.tab = hsla(t.tab_bg_normal);
    colors.tab_active = hsla(t.tab_bg_active);
    colors.tab_foreground = hsla(t.text_muted);
    colors.tab_active_foreground = hsla(t.text_active);
    colors.title_bar = hsla(t.tab_bg_normal);
    colors.title_bar_border = hsla(t.title_border_color);
    colors.status_bar = hsla(t.panel_bg);
    colors.status_bar_border = hsla(t.border_color);

    // --- sidebar (auto-hide strip) ---
    colors.sidebar = hsla(t.sidebar_bg);
    colors.sidebar_border = hsla(t.border_color);
    colors.sidebar_foreground = hsla(t.text_muted);
    colors.sidebar_accent = hsla(t.sidebar_tab_bg_hover_start);
    colors.sidebar_accent_foreground = hsla(t.text_active);
    colors.sidebar_primary = hsla(t.panel_bg);
    colors.sidebar_primary_foreground = hsla(t.text_active);

    // --- lists / tables: zebra rows take alternate_base ---
    colors.list = hsla(t.panel_bg);
    colors.list_hover = hsla(t.tab_bg_hover);
    colors.list_active = hsla(t.highlight);
    colors.list_active_border = hsla(t.accent_color);
    colors.list_even = hsla(t.alternate_base);
    colors.list_head = hsla(t.tab_bg_normal);
    colors.table = hsla(t.panel_bg);
    colors.table_hover = hsla(t.tab_bg_hover);
    colors.table_active = hsla(t.highlight);
    colors.table_active_border = hsla(t.accent_color);
    colors.table_even = hsla(t.alternate_base);
    colors.table_head = hsla(t.tab_bg_normal);
    colors.table_head_foreground = hsla(t.text_muted);
    colors.table_foot = hsla(t.tab_bg_normal);
    colors.table_foot_foreground = hsla(t.text_muted);
    colors.table_row_border = hsla(t.border_color);
    colors.description_list_label = hsla(t.tab_bg_normal);
    colors.description_list_label_foreground = hsla(t.text_muted);

    // --- popovers ride Lace's tooltip pair ---
    colors.popover = hsla(t.tooltip_bg);
    colors.popover_foreground = hsla(t.tooltip_text);

    // --- containers / controls ---
    colors.accordion = hsla(t.panel_bg);
    colors.group_box = hsla(t.panel_bg);
    colors.group_box_foreground = hsla(t.text);
    colors.slider_bar = hsla(t.color_mid);
    colors.slider_thumb = hsla(t.accent_color);
    colors.switch = hsla(t.color_mid);
    colors.switch_thumb = hsla(t.button_bg);

    // --- scrollbars ---
    colors.scrollbar = hsla(t.panel_bg);
    colors.scrollbar_thumb = hsla(t.border_color);
    colors.scrollbar_thumb_hover = hsla(t.color_mid);

    // --- charts ---
    colors.chart_1 = hsla(t.accent_color);
    colors.chart_2 = hsla(t.success);
    colors.chart_3 = hsla(t.warning);
    colors.chart_4 = hsla(t.error);
    colors.chart_5 = hsla(t.info);
    colors.chart_bullish = hsla(t.success);
    colors.chart_bearish = hsla(t.error);
    colors.chart_grid = hsla(t.border_color);

    // --- base 16 stand-ins from the theme's own hues ---
    colors.red = hsla(t.error);
    colors.red_light = hsla(shade(t.error));
    colors.green = hsla(t.success);
    colors.green_light = hsla(shade(t.success));
    colors.blue = hsla(t.info);
    colors.blue_light = hsla(shade(t.info));
    colors.yellow = hsla(t.warning);
    colors.yellow_light = hsla(shade(t.warning));
    colors.magenta = hsla(t.accent_color);
    colors.magenta_light = hsla(t.accent_bright);
    colors.cyan = hsla(t.info);
    colors.cyan_light = hsla(shade(t.info));
}

/// The non-colour knobs: radii, scrollbar mode, mode.
pub fn apply_tokens(theme: &mut Theme, t: &Tokens) {
    apply_to_theme_color(&mut theme.colors, t);
    // Keep the legacy resolved tokens in step with the colors we wrote.
    theme.tokens = ThemeTokens::from(&theme.colors);
    // Outline visibility, without the depth pass: the palette's border is a
    // translucent dock-chrome value, and composited onto a 1px control edge
    // it all but vanishes (see `BaseStyle::apply`). Give the shared control
    // slot the indicator treatment — a text-mixed stroke lifted to the UI
    // floor — so Default buttons and fields keep a findable edge in Theme
    // mode too. Structural `border` stays at chassis value; `LaceBase`
    // re-derives this slot from the spec's own contrast level.
    let ui = contrast_target(Role::Ui, Contrast::Normal);
    let stroke = color::mix(t.input_bg, t.text, t.outline_strength);
    theme.colors.input = hsla(color::ensure_contrast(
        stroke,
        t.panel_bg,
        ui * INDICATOR_FLOOR_SCALE,
    ));
    // gpui-kit has one control-radius slot, and stock buttons read it
    // (`ButtonRounded::Medium`); the Lace button radius owns that slot, so a
    // theme override re-rounds every stock button with no widget code.
    theme.radius = px(t.button_radius as f32);
    theme.radius_lg = px(t.corner_radius as f32);
    theme.scrollbar_mode = match t.scrollbar {
        Scrollbar::Thin => ScrollbarMode::Hover,
        Scrollbar::Expanding => ScrollbarMode::Scrolling,
        Scrollbar::Fusion => ScrollbarMode::Always,
    };
    theme.mode = if t.is_light {
        gpui_kit::component::theme::ThemeMode::Light
    } else {
        gpui_kit::component::theme::ThemeMode::Dark
    };
}

/// Which widget rendering sits on a Lace palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WidgetStyle {
    /// The palette over gpui-kit's stock widgets.
    #[default]
    Theme,
    /// The palette plus [`BaseStyle`](crate::base_style::BaseStyle):
    /// LaceStyle's flat outlines, state steps, focus ring, scrollbar and
    /// slider mixes, plus a shallow gradient depth pass.
    LaceBase,
}

impl WidgetStyle {
    /// A short label for a toggle or a status line.
    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme only",
            Self::LaceBase => "Lace style",
        }
    }

    /// True for [`WidgetStyle::LaceBase`].
    pub fn is_lace_base(self) -> bool {
        matches!(self, Self::LaceBase)
    }
}

/// Paint the running app with the named theme. `false` when the name is not
/// one of the curated presets in [`crate::ALL`].
pub fn apply(name: &str, cx: &mut App) -> bool {
    apply_styled(name, WidgetStyle::Theme, cx)
}

/// Paint the running app with the named theme and LaceStyle's flat widget
/// layer. `false` when the name is not one of the curated presets.
pub fn apply_base(name: &str, cx: &mut App) -> bool {
    apply_styled(name, WidgetStyle::LaceBase, cx)
}

/// Paint the running app with the named theme and the chosen widget
/// rendering. `false` when the name is not one of the curated presets.
pub fn apply_styled(name: &str, style: WidgetStyle, cx: &mut App) -> bool {
    match crate::themes::by_name(name) {
        Some(spec) => {
            apply_spec_styled(spec, style, cx);
            true
        }
        None => false,
    }
}

/// Build and apply a [`ThemeSpec`] the caller owns.
pub fn apply_spec(spec: &ThemeSpec, cx: &mut App) {
    apply_spec_styled(spec, WidgetStyle::Theme, cx);
}

/// The recipe the running app was painted with, kept so the modern-look
/// toggle can repaint without the caller having to hand it back: a spec, a
/// widget rendering, and whatever role overrides sat on top.
#[derive(Clone, Debug)]
struct Recipe {
    spec: ThemeSpec,
    style: WidgetStyle,
    overrides: crate::overrides::ThemeOverrides,
}

#[derive(Clone, Default)]
struct Appearance {
    modern: bool,
    pill_tabs: bool,
    pill_radius: Option<Pixels>,
    applied: Option<Recipe>,
}

impl Global for Appearance {}

/// Whether the optional modern look is enabled for this application.
pub fn modern_look(cx: &App) -> bool {
    cx.try_global::<Appearance>().is_some_and(|settings| settings.modern)
}

/// Toggle the modern look and refresh open windows. The choice carries over
/// when applying another theme. Defaults to off.
pub fn set_modern_look(enabled: bool, cx: &mut App) {
    let mut settings = cx.try_global::<Appearance>().cloned().unwrap_or_default();
    if settings.modern == enabled {
        return;
    }
    settings.modern = enabled;
    let applied = settings.applied.clone();
    cx.set_global(settings);
    match applied {
        Some(recipe) => {
            apply_recipe(recipe, cx);
        }
        None => cx.refresh_windows(),
    }
}

/// Whether dock tabs and sidebar rail buttons are drawn as pills. Independent
/// of the modern look; defaults to off.
pub fn pill_tabs(cx: &App) -> bool {
    cx.try_global::<Appearance>().is_some_and(|settings| settings.pill_tabs)
}

/// Toggle pill tabs and refresh open windows. The choice carries over when
/// applying another theme.
pub fn set_pill_tabs(enabled: bool, cx: &mut App) {
    let mut settings = cx.try_global::<Appearance>().cloned().unwrap_or_default();
    if settings.pill_tabs == enabled {
        return;
    }
    settings.pill_tabs = enabled;
    let applied = settings.applied.clone();
    cx.set_global(settings);
    match applied {
        Some(recipe) => {
            apply_recipe(recipe, cx);
        }
        None => cx.refresh_windows(),
    }
}

/// The optional pill-radius override in pixels. `None` follows the theme's
/// own tab/control radius; only used while pill tabs are on.
pub fn pill_radius(cx: &App) -> Option<Pixels> {
    cx.try_global::<Appearance>().and_then(|settings| settings.pill_radius)
}

/// Set (or clear, with `None`) the pill-radius override and refresh open
/// windows. The choice carries over when applying another theme.
pub fn set_pill_radius(radius: Option<Pixels>, cx: &mut App) {
    let radius = radius.map(|r| r.max(px(0.)));
    let mut settings = cx.try_global::<Appearance>().cloned().unwrap_or_default();
    if settings.pill_radius == radius {
        return;
    }
    settings.pill_radius = radius;
    let applied = settings.applied.clone();
    cx.set_global(settings);
    match applied {
        Some(recipe) => {
            apply_recipe(recipe, cx);
        }
        None => cx.refresh_windows(),
    }
}

#[derive(Clone, Copy)]
struct ShadowScale {
    strength: f32,
    blur: f32,
}

impl Default for ShadowScale {
    fn default() -> Self {
        Self {
            strength: 1.0,
            blur: 1.0,
        }
    }
}

impl Global for ShadowScale {}

/// The global shadow opacity and blur multipliers from [`LaceStyle`]. The
/// dock and sidebar shadows use these so they follow the same settings as
/// the widgets.
///
/// [`LaceStyle`]: https://docs.rs/lace-widgets
pub fn shadow_scale(cx: &App) -> (f32, f32) {
    cx.try_global::<ShadowScale>()
        .map_or((1.0, 1.0), |scale| (scale.strength, scale.blur))
}

/// Mirror [`LaceStyle`]'s `shadow_strength`/`shadow_blur` for the dock and
/// sidebar shadows. `lace_widgets::style::install` calls this.
///
/// [`LaceStyle`]: https://docs.rs/lace-widgets
pub fn set_shadow_scale(strength: f32, blur: f32, cx: &mut App) {
    cx.set_global(ShadowScale {
        strength: strength.max(0.0),
        blur: blur.max(0.0),
    });
}

/// Modern elevation shadows scaled by the app's global shadow settings, or
/// empty when the modern look is off.
pub fn elevation_shadows(
    elevation: crate::modern::Elevation,
    is_light: bool,
    extra: f32,
    cx: &App,
) -> Vec<gpui_kit::gpui::BoxShadow> {
    if !modern_look(cx) {
        return Vec::new();
    }
    let (strength, blur) = shadow_scale(cx);
    crate::modern::box_shadows_scaled(elevation, is_light, strength, blur, extra)
}

/// Build and apply a [`ThemeSpec`] with the chosen widget rendering.
pub fn apply_spec_styled(spec: &ThemeSpec, style: WidgetStyle, cx: &mut App) {
    apply_recipe(
        Recipe {
            spec: *spec,
            style,
            overrides: crate::overrides::ThemeOverrides::default(),
        },
        cx,
    );
}

/// A theme as it reached the screen: the spec that derived it, its tokens —
/// role overrides included — and what Lace had to adjust to publish them.
///
/// A host that builds a palette of its own from the same theme (lace-widgets
/// does) takes both halves from here, so its widgets and gpui-kit's agree.
#[derive(Clone, Debug, PartialEq)]
pub struct Published {
    pub spec: ThemeSpec,
    pub tokens: Tokens,
    pub report: crate::overrides::OverrideReport,
}

/// Apply a [`ThemeSpec`] with a sparse set of role overrides on top, through
/// the normal apply path: `ThemeColor`, the dock tab strips, the sidebar
/// rails and the drop overlay all follow, and so does anything the host
/// derives from the returned [`Published`].
///
/// The overrides are held to Lace's rules by
/// [`crate::overrides::resolve`], which reports what it had to move.
pub fn apply_overrides(
    base: &ThemeSpec,
    overrides: &crate::overrides::ThemeOverrides,
    cx: &mut App,
) -> Published {
    apply_overrides_styled(base, overrides, WidgetStyle::Theme, cx)
}

/// [`apply_overrides`] with a chosen widget rendering.
pub fn apply_overrides_styled(
    base: &ThemeSpec,
    overrides: &crate::overrides::ThemeOverrides,
    style: WidgetStyle,
    cx: &mut App,
) -> Published {
    apply_recipe(
        Recipe {
            spec: *base,
            style,
            overrides: overrides.clone(),
        },
        cx,
    )
}

/// Read a theme out of `json` ([`crate::theme_json::parse_one`]), put
/// `overrides` on top, and apply it.
///
/// The one call a host needs for "load a theme file": a parse failure is a
/// value, and the running theme is left alone.
pub fn apply_theme_json(
    json: &str,
    overrides: Option<&crate::overrides::ThemeOverrides>,
    cx: &mut App,
) -> Result<Published, crate::theme_json::ThemeJsonError> {
    let spec = crate::theme_json::parse_one(json)?;
    let published = match overrides {
        Some(overrides) => apply_overrides(&spec, overrides, cx),
        None => {
            apply_spec(&spec, cx);
            Published {
                spec,
                tokens: crate::build(&spec),
                report: crate::overrides::OverrideReport::default(),
            }
        }
    };
    Ok(published)
}

/// Build, resolve and publish one recipe, keeping it for the modern-look and
/// pill-tab toggles.
fn apply_recipe(recipe: Recipe, cx: &mut App) -> Published {
    let mut settings = cx.try_global::<Appearance>().cloned().unwrap_or_default();
    settings.applied = Some(recipe.clone());
    let modern = settings.modern;
    let pill_tabs = settings.pill_tabs;
    let pill_radius = settings.pill_radius;
    cx.set_global(settings);
    let (spec, tokens, report) = resolve_recipe(&recipe, modern);
    publish(&spec, &tokens, recipe.style, modern, pill_tabs, pill_radius, cx);
    Published {
        spec,
        tokens,
        report,
    }
}

/// The spec and tokens a recipe resolves to: the modern look adjusts the
/// spec, and role overrides land last so they win.
fn resolve_recipe(
    recipe: &Recipe,
    modern: bool,
) -> (ThemeSpec, Tokens, crate::overrides::OverrideReport) {
    let base;
    let spec = if modern {
        base = crate::modern::theme_spec(&recipe.spec, &crate::build(&recipe.spec));
        &base
    } else {
        &recipe.spec
    };
    crate::overrides::resolve(spec, &recipe.overrides)
}

/// Paint an app with tokens that are already resolved.
fn publish(
    spec: &ThemeSpec,
    tokens: &Tokens,
    style: WidgetStyle,
    modern: bool,
    pill_tabs: bool,
    pill_radius: Option<Pixels>,
    cx: &mut App,
) {
    {
        let theme = Theme::global_mut(cx);
        apply_tokens(theme, tokens);
        // Install the derived syntax theme with the rest of the palette, before
        // `Theme::sync_base` rebuilds TextView defaults/highlighters so code
        // and editor styling switch atomically.
        #[cfg(all(feature = "gpui-kit", feature = "mordant"))]
        crate::syntax::install_highlight_theme(theme, tokens, spec.name);
        if style == WidgetStyle::LaceBase {
            crate::base_style::BaseStyle::from_spec(spec, tokens).apply(theme, tokens);
        } else {
            // LaceStyle gates the ring on focus_width; gpui-kit's stock
            // default is on.
            theme.focus_ring = true;
            if modern {
                let neutral = crate::modern::raised_fill(tokens.button_bg, tokens.text);
                let primary =
                    crate::modern::raised_fill(tokens.accent_color, tokens.highlighted_text);
                theme.tokens.button.background = neutral;
                theme.tokens.button_secondary.background = neutral;
                theme.tokens.button_primary.background = primary;
            }
        }
    }
    let mut edges = tab_edges(tokens);
    edges.pill = pill_tabs;
    edges.pill_radius = pill_radius;
    crate::edge_tabs::TabEdgeStyle::install(edges, cx);
    let mut sidebars = sidebar_style(tokens);
    sidebars.pill = pill_tabs;
    sidebars.pill_radius = pill_radius;
    crate::sidebar::SidebarStyle::install(sidebars, cx);
    crate::floating::DropOverlayStyle::install(drop_overlay_style(tokens), cx);
    // Colors were edited through `global_mut`, which does not rebuild the
    // Base projection (the stock scrollbar and resize handles) on its own.
    Theme::sync_base(cx);
    lace_scrollbar_shape(cx);
    cx.refresh_windows();
}

/// Give gpui-kit's stock scrollbar (text areas, lists) lace-widgets'
/// geometry: a 14 px lane with a slim 4 px pill that grows to 6 px, centred.
fn lace_scrollbar_shape(cx: &mut App) {
    use gpui_kit::base;
    use gpui_kit::gpui::px;
    let (track, thumb, hover) = {
        let t = Theme::global(cx);
        (t.colors.scrollbar, t.tokens.scrollbar_thumb.background, t.tokens.scrollbar_thumb_hover.background)
    };
    let track_hover = gpui_kit::gpui::Hsla { a: (track.a * 187.0 / 129.0).min(1.0), ..track };
    let styles = base::ScrollbarStyles::default()
        .track(|s| s.bg(track).width(px(14.)))
        .track_hover(|s| s.bg(track_hover).width(px(14.)))
        .track_active(|s| s.bg(track_hover).width(px(14.)))
        .thumb(|s| s.bg(thumb).width(px(4.)).inset(px(5.)).radius(px(2.)))
        .thumb_hover(|s| s.bg(hover).width(px(6.)).inset(px(4.)).radius(px(3.)))
        .thumb_active(|s| s.bg(hover).width(px(6.)).inset(px(4.)).radius(px(3.)));
    let b = base::Theme::global_mut(cx);
    b.scrollbar = b.scrollbar.clone().with_styles(styles);
}

/// Cycle to the next curated theme (Lace's dark-to-light order). Returns the
/// name applied — handy for a button label: whatever name was current before
/// (case/`-`/space-insensitive), the theme after it in [`crate::ALL`] is now
/// on screen.
pub fn apply_next(current: &str, cx: &mut App) -> &'static str {
    apply_next_styled(current, WidgetStyle::Theme, cx)
}

/// [`apply_next`] with a chosen widget rendering.
pub fn apply_next_styled(current: &str, style: WidgetStyle, cx: &mut App) -> &'static str {
    let names = crate::themes::ALL;
    let norm = current.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    let ix = names
        .iter()
        .position(|s| s.name == norm)
        .map_or(0, |i| (i + 1) % names.len());
    let next = names[ix].name;
    apply_styled(next, style, cx);
    next
}

/// The dock tab-strip edges a theme asks for: the title rule, tab outlines
/// and the active-tab bar. All zero for themes that set none, which keeps
/// the stock strip.
pub fn tab_edges(t: &Tokens) -> crate::edge_tabs::TabEdgeStyle {
    crate::edge_tabs::TabEdgeStyle {
        rule: px(t.title_rule as f32),
        rule_color: hsla(t.title_border_color),
        rule_focus: hsla(t.title_focus_border),
        outline: px(t.tab_outline as f32),
        outline_color: hsla(t.tab_border_normal),
        outline_active: hsla(t.tab_border_active),
        indicator: t.tab_indicator_pos,
        indicator_width: px(t.tab_indicator_width as f32),
        indicator_color: hsla(t.tab_indicator),
        radius: px(t.tab_radius as f32),
        height: px(t.title_height as f32),
        dimming: t.tab_dimming,
        outline_unfocused: t.tab_border_unfocused.map(hsla),
        below_title: t.border_below_title,
        frame_focus: hsla(t.focus_border_color),
        frame_width: px(t.border_width as f32),
        frame_radius: px(t.corner_radius as f32),
        panel_bg: Some(hsla(t.panel_bg)),
        pill: false,
        pill_radius: None,
    }
}

/// The auto-hide sidebars a theme asks for: Lace's 30px rail, its tabs
/// (outlined on the edge themes, flat on the classic ones) and the slide-out
/// panel, which takes the theme's own corner radius and border.
pub fn sidebar_style(t: &Tokens) -> crate::sidebar::SidebarStyle {
    let outline = px(t.sidebar_tab_outline as f32);
    crate::sidebar::SidebarStyle {
        rail: px(30.),
        rail_bg: hsla(t.sidebar_bg),
        tab_bg_active: hsla(t.sidebar_tab_bg_active),
        tab_bg_hover: hsla(t.sidebar_tab_bg_hover_start),
        tab_bg_hover_end: hsla(t.sidebar_tab_bg_hover_end),
        tab_text: hsla(t.sidebar_tab_text_normal),
        tab_text_active: hsla(t.sidebar_tab_text_active),
        outline,
        outline_normal: hsla(t.sidebar_tab_border_normal),
        outline_active: hsla(t.sidebar_tab_border_active),
        outline_hover: hsla(t.sidebar_tab_border_hover),
        flat: t.sidebar_tab_flat,
        tab_radius: px(t.tab_radius as f32),
        indicator: hsla(t.sidebar_indicator),
        indicator_width: if outline > px(0.) { outline } else { px(t.tab_indicator_width as f32) },
        panel_bg: hsla(t.sidepanel_bg),
        panel_border: hsla(t.sidepanel_border),
        panel_focus: hsla(t.sidepanel_focus_border),
        panel_border_width: px(t.border_width as f32),
        panel_radius: px(t.corner_radius as f32),
        title_text: hsla(t.sidepanel_title_text),
        title_height: px(30.),
        pill: false,
        pill_radius: None,
    }
}

/// The chassis a theme rides, as gpui-kit's panel chrome: the Basics' 4px
/// classic chassis keeps the plain title, the 10px card chassis (neo and
/// the neons, with their 8px tabs) always shows the tab bar.
pub fn dock_chrome(spec: &ThemeSpec) -> PanelStyle {
    if spec.corner_radius >= 10.0 || spec.tab_radius >= 8.0 {
        PanelStyle::TabBar
    } else {
        PanelStyle::Auto
    }
}

/// The curated presets as Lace-flavoured JSON, for Lace's Theme Studio or a
/// `ThemeRegistry::load_themes_from_str` round trip.
///
/// Every spec field is written, so [`crate::theme_json::parse`] gives the
/// presets back unchanged — the round trip is tested there.
pub fn theme_set_json() -> String {
    crate::theme_json::theme_set_json(&crate::themes::ALL)
}

/// One theme in the same form, for a host that saves the palette it applied
/// and reads it back through [`crate::theme_json::parse_one`].
pub fn theme_json(spec: &ThemeSpec) -> String {
    crate::theme_json::spec_json(spec)
}

/// The scrollbar mapping, exposed for tests and callers that manage
/// `ScrollbarMode` themselves.
pub fn scrollbar_mode(s: Scrollbar) -> ScrollbarMode {
    match s {
        Scrollbar::Thin => ScrollbarMode::Hover,
        Scrollbar::Expanding => ScrollbarMode::Scrolling,
        Scrollbar::Fusion => ScrollbarMode::Always,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::by_name;

    #[test]
    fn hsla_extremes_hold() {
        let w = hsla([255, 255, 255, 255]);
        assert!((w.l - 1.0).abs() < 1e-4, "white lightness {}", w.l);
        assert!(w.a > 0.99, "white alpha {}", w.a);
        let b = hsla([0, 0, 0, 255]);
        assert!(b.l.abs() < 1e-4, "black lightness {}", b.l);
        let accent = hsla([255, 0, 127, 255]);
        assert!(accent.s > 0.9, "neon pink saturation {}", accent.s);
    }

    #[test]
    fn control_edge_stays_findable() {
        // The transferred visibility rule: the shared control slot (Default
        // button hairlines, field edges) must be opaque and hold the UI
        // floor against the panel — the raw translucent border does not.
        use gpui_kit::gpui::Rgba as GpuiRgba;

        for name in ["midnight", "light", "cyberpunk_neon"] {
            let t = crate::build(by_name(name).unwrap());
            let mut theme = Theme::default();
            apply_tokens(&mut theme, &t);
            let input = theme.colors.input;
            assert!(
                (input.a - 1.0).abs() < 1e-6,
                "{name}: control edge must be opaque"
            );
            let c: GpuiRgba = input.into();
            let back = [
                (c.r * 255.0).round() as u8,
                (c.g * 255.0).round() as u8,
                (c.b * 255.0).round() as u8,
                255,
            ];
            let ratio = color::contrast_ratio(back, t.panel_bg);
            let floor = contrast_target(Role::Ui, Contrast::Normal) * INDICATOR_FLOOR_SCALE;
            assert!(
                ratio + 1e-6 >= floor,
                "{name}: control edge {ratio:.2} below floor {floor:.2}"
            );
        }
    }

    #[test]
    fn scrollbar_mapping() {
        assert!(matches!(
            scrollbar_mode(Scrollbar::Expanding),
            ScrollbarMode::Scrolling
        ));
        assert!(matches!(
            scrollbar_mode(Scrollbar::Fusion),
            ScrollbarMode::Always
        ));
    }

    #[test]
    fn chrome_follows_geometry() {
        assert_eq!(
            dock_chrome(by_name("cyberpunk_neon").unwrap()),
            PanelStyle::TabBar
        );
        assert_eq!(dock_chrome(by_name("midnight").unwrap()), PanelStyle::Auto);
    }

    #[test]
    fn sidebars_follow_the_theme() {
        use crate::engine::SideTabFlat;
        let style = |name| sidebar_style(&crate::build(by_name(name).unwrap()));

        // Classic: flat tabs, no outline, the indicator as thick as the
        // theme's tab bar (1.5 px for the Basics, 2 px for editor classics).
        let classic = style("midnight");
        assert_eq!(classic.outline, px(0.));
        assert_eq!(classic.flat, SideTabFlat::All);
        assert_eq!(classic.indicator_width, px(1.5));
        assert_eq!(style("dracula").indicator_width, px(2.));

        // Edge themes outline every tab, the indicator matching the outline,
        // and the slide-out panel takes the theme's radius and border.
        let violet = style("violet_haze");
        assert_eq!(violet.outline, px(2.));
        assert_eq!(violet.flat, SideTabFlat::None);
        assert_eq!(violet.indicator_width, px(2.));
        assert_eq!(violet.rail, px(30.));
        assert_eq!(style("neon_dusk").flat, SideTabFlat::Outward);
        assert_eq!(style("slate_amber").outline, px(1.5));
    }

    #[test]
    fn tab_edges_follow_the_theme() {
        use crate::engine::TabIndicator;
        let edges = |name| tab_edges(&crate::build(by_name(name).unwrap()));

        // A classic theme underlines its active tab, as Lace's stock tab
        // bar does, but has no outline or rule.
        let plain = edges("midnight");
        assert!(plain.draws_tabs() && !plain.has_rule());
        assert_eq!(plain.indicator, TabIndicator::Bottom);
        assert_eq!(plain.indicator_width, px(1.5));
        let neo = edges("dark_neo");
        assert_eq!(neo.indicator_width, px(1.5));
        assert_eq!(neo.frame_width, px(2.));
        assert_eq!(neo.rule, px(1.5));
        assert_eq!(edges("tokyo_night").indicator, TabIndicator::None);
        assert_eq!(edges("violet_haze").indicator, TabIndicator::None);

        // Outlined: 2px tabs on a 2px rule; the inactive outline survives
        // the contrast pass as authored.
        let violet = edges("violet_haze");
        assert!(violet.draws_tabs() && violet.has_rule());
        assert_eq!(violet.outline, px(2.));
        assert_eq!(violet.outline_color, hsla([98, 114, 164, 200]));

        // midnight_haze outlines the active tab alone.
        let midnight = edges("midnight_haze");
        assert_eq!(midnight.outline_color.a, 0.0);
        assert!(midnight.outline_active.a > 0.9);

        // cyberpunk_edge: no outline, a bottom bar and an accent rule on focus.
        let cyber = edges("cyberpunk_edge");
        assert_eq!(cyber.outline, px(0.));
        assert_eq!(cyber.indicator, crate::engine::TabIndicator::Bottom);
        assert_eq!(cyber.rule_focus, hsla([255, 154, 0, 255]));
    }

    #[test]
    fn tab_edges_follow_focus_like_lace() {
        let edges = |name| tab_edges(&crate::build(by_name(name).unwrap()));
        let bg = hsla([36, 40, 52, 255]);

        // midnight_haze: the outline, and the frame continuing it, exist
        // only while the group holds focus.
        let midnight = edges("midnight_haze");
        assert!(midnight.below_title);
        assert_eq!(midnight.active_outline(true, bg), Some(midnight.outline_active));
        assert_eq!(midnight.active_outline(false, bg), None);
        assert_eq!(midnight.below_title_frame(false, bg).map(|c| c.a), Some(0.0));
        assert_eq!(midnight.rule_for(true, bg), midnight.outline_active);

        // violet_haze dims instead: halfway into the tab's fill.
        let violet = edges("violet_haze");
        let dim = violet.active_outline(false, bg).unwrap();
        assert_ne!(dim, violet.outline_active);
        assert!(dim.a > 0.9);

        // Classic editor palettes keep full strength unfocused.
        assert!(!edges("dracula").dimming);
        assert!(edges("slate_amber").dimming && !edges("slate_amber").below_title);
    }

    #[test]
    fn theme_set_json_lists_all() {
        let json = theme_set_json();
        for spec in crate::themes::ALL {
            assert!(json.contains(&format!("\"name\":\"{}\"", spec.name)));
        }
    }
}

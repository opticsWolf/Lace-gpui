# Lace Theme Studio

A small desktop app for building a custom [Lace](../README.md) theme **live**.
It uses `lace-gpui` (`gpui-fast`), `lace-widgets` and `gpui-kit` the same way
`examples/lace_workbench.rs` does: `skin::apply_overrides_styled` paints
gpui-kit, `lace_widgets::install` installs the matching `LaceStyle`, and a
real Lace dock (`GeometryDockSkin` + `Sidebars`) shows the result.

```sh
cargo run -p lace-theme-studio
```

The window is split in two:

- **Left — editor.** Collapsible sections, every change applied immediately
  (no Apply button):
  - **Base theme** — start from any of the 37 built-in themes, revert to the
    base theme, or reset everything.
  - **Palette** — every colour field of `ThemeSpec` (required seeds and the
    optional colours, each optional one has a tick to follow derivation).
    Colours open a popup with a hex input and OKLCH Lightness / Chroma / Hue /
    Alpha sliders. A red `x.x:1` badge appears beside a colour whose text
    contrast misses the theme's text ratio (`contrast_target(Role::Text,
    contrast)`).
  - **ThemeSpec derivation** — light/dark, contrast level, depth, selection,
    scrollbar look, title/hover mode, tab indicator, sidebar flat edge,
    `keep_tint`, tab dimming and frame-below-title.
  - **Style / geometry** — the numeric theme geometry (control, button,
    frame, card and tab radii; border width; outline strength; focus width;
    title height/rule; tab outline and indicator width; sidebar outline) and
    the `LaceStyle` knobs the spec doesn't carry: font scale, control height,
    splitter grip, scrollbar width / resting thickness / grow time / overlay,
    field outline.
  - **Role overrides** — every overridable role from `src/overrides.rs`
    (canonical name plus a gloss), each with an override checkbox and colour
    field. A role Lace moves to hold contrast shows `→ #rrggbb` with the
    published colour. Roles Lace cannot override (`overrides::UNSUPPORTED`)
    are listed with Lace's reason.
  - **App profile** — modern look, pill tabs (with an optional pill radius
    override), gpui-kit widget style (`Theme only` vs `LaceBase`), dock
    geometry preset (`Flagship` / `Minimal` / `Stock`, with optional
    individual gap / outer inset / panel radius numbers), and sidebar focus
    mode (`Take Focus & Restore`, `Take Focus Only`, `No Transfer`).
  - Per-section resets, `Revert to base theme`, `Reset all`, and Undo/Redo
    (`Ctrl+Z` / `Ctrl+Y`, also in the Edit menu). A burst of changes to the
    same field coalesces into one undo step.
- **Right — live preview.** A Lace dock with Controls (buttons, checks,
  radios, switches, inputs, combo box, spinner, sliders, progress, tags,
  alert, tooltip and a popup surface), Data (`ItemView` table with scrollbars
  plus a text area), Chart (a small `lace-viz-gpui::LinePlot` and a tab
  widget) and a Palette panel pinned to the right sidebar rail showing the
  resolved `LaceStyle` palette and live values. The dock itself restyles with
  the theme and the app profile.

## File menu

- **New from built-in theme** — submenu of the 37 presets; starts a fresh
  document (theme, style and app profile at defaults).
- **Open…** — native picker (`cx.prompt_for_paths`). Reads studio documents
  and plain theme JSON files (missing sections take defaults; a theme set
  loads its first theme).
- **Save** (`Ctrl+S`) / **Save As…** — native save picker
  (`cx.prompt_for_new_path`) writing the studio document.
- **Export palette-only theme JSON…** — writes the `theme` section alone,
  compatible with `skin::apply_theme_json` and the existing theme JSON
  format.

The last session is autosaved after every change to
`%APPDATA%\Lace\ThemeStudio\session.studio.json` (or
`~/.config/lace-theme-studio/`), and restored on the next launch.

## JSON format

A studio file is one JSON object; see
[`examples/sample.studio.json`](examples/sample.studio.json).

```json
{
  "version": 1,
  "theme": { "name": "violet_haze", "base": "#17141f", "accent": "#a671ff", "text": "#e8e0f5" },
  "overrides": { "accent": "#ff9a00" },
  "style": {
    "font_scale": 1.05,
    "control_height": 26.0,
    "splitter_length": 56.0,
    "field_outline": true,
    "scrollbar_width": 14.0,
    "scrollbar_rest": 4.0,
    "scrollbar_grow_ms": 300.0,
    "scrollbar_overlay": true
  },
  "app": {
    "modern_look": true,
    "pill_tabs": true,
    "pill_radius": 12.0,
    "widget_style": "lace_base",
    "dock_preset": "flagship",
    "dock": { "gap": null, "gap_outer": null, "panel_radius": null },
    "sidebar_focus": "take_and_restore"
  }
}
```

- `version` — format version (`1`).
- `theme` — the existing theme JSON (`src/theme_json.rs`): every `ThemeSpec`
  field, same names as `skin::theme_json`. Partial objects and plain theme
  files load; anything missing takes its default. (`name` is the base theme's
  name; it is not edited in the UI.)
- `overrides` — role name → hex colour. The same spot names
  `ThemeOverrides::parse` / `from_map` take on top of a theme.
- `style` — the `LaceStyle` values the theme spec does not carry. Radii,
  focus width, outline strength and scrollbar mode live in `theme`, because
  `LaceStyle::new` derives them from the spec.
- `app` — app-side profile, all optional with defaults:
  - `modern_look` (bool, default `false`) → `skin::set_modern_look`;
  - `pill_tabs` (bool, default `false`) → `skin::set_pill_tabs` and
    `LaceStyle::pill_tabs`: draws dock tab bars, sidebar rail buttons and
    LaceStyle tab bars as separate rounded pills in the regular bar height
    and rail-tab size, outlined from the theme's tab-line tokens with the
    active-tab colour highlighted. Independent of `modern_look`; with both
    on, active and hovered pills cast soft shadows;
  - `pill_radius` (px number or `null`, default `null`) →
    `skin::set_pill_radius` and `LaceStyle::pill_radius`: overrides the
    theme's tab/control radius only in pill mode. `null` uses the theme
    default; a value at least half the pill height gives fully round ends;
  - `widget_style` (`"theme"` | `"lace_base"`, default `"theme"`) →
    `skin::WidgetStyle`;
  - `dock_preset` (`"flagship"` | `"minimal"` | `"stock"`, default
    `"flagship"`), plus `dock.gap`, `dock.gap_outer`, `dock.panel_radius`
    optional overrides → `DockGeometryStyle`;
  - `sidebar_focus` (`"take_and_restore"` | `"take_only"` | `"no_transfer"`,
    default `"take_and_restore"`) → `SidebarFocus`.

All sections except `theme` are optional when loading. A plain theme JSON
file (the palette-only format) loads as palette + default overrides/style/app.

### Why app profile is not in the theme

Modern look, pill tabs and their radius, the dock geometry preset and sidebar
focus are *how an application presents* the palette, not colours of the
palette itself. A
different host may want its own dock geometry or focus policy, so the theme
stays palette-only: `theme` is the same JSON `skin::apply_theme_json` already
reads, and the profile lives in the optional `app` section of the studio
document. Apps can choose whether to honour the profile. The same applies to
`widget_style`: it selects gpui-kit stock rendering, while `LaceStyle`
widgets always use the installed LaceStyle.

## Library changes

The studio builds on the public API (`skin::apply_overrides_styled`,
`skin::set_modern_look`, `skin::set_pill_tabs`, `skin::set_pill_radius`,
`skin::set_shadow_scale`, `lace_widgets::install`, `set_font_scale`,
`GeometryDockSkin::set_style`, `Sidebars::set_focus_behavior`,
`overrides::{UNSUPPORTED, resolve}`, `theme_json::*`). Pill tabs added
`pill_tabs` / `pill_radius` to `LaceStyle`, `TabEdgeStyle` and
`SidebarStyle`, with the app-level toggle and radius in `skin`. The only
workspace membership change was adding `theme-studio` to the root `members`
list.

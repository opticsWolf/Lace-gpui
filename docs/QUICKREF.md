# lace-gpui quick reference

A cheat sheet for the public API. [README.md](../README.md) explains what
each piece is for, [ARCHITECTURE.md](ARCHITECTURE.md) explains how the pieces
connect, and [README.md](../README.md#examples) lists the examples.

## Setup

```toml
[dependencies]
lace-gpui = { version = "0.5", features = ["gpui-fast"] }
```

`gpui-fast` is the recommended backend; `gpui-pre` selects gpui 0.3. Both
imply the visualization stack and its GPUI adapters. Add `wgpu` for the
offscreen `WgpuPresenter`, and on Windows with `gpui-fast` add
`shared-texture` for `SharedTexturePresenter`. `gpui-kit` enables the bridge
modules but needs one of the backend features as well.

Workspace builds pin the patched GPUI dependencies under `patches/`:
`gpui-fast` 0.1.23 paint-cost fixes, `gpui-fast-windows` PR #268,
`gpui-fast-d3d11` shared-texture transport and `gpui-base` scrollbar/Mordant
changes. Downstream applications needing those fixes must declare the same
`[patch.crates-io]` entries; see `patches/README.md`.

```rust
gpui_kit::init(cx);
lace_gpui::skin::apply("midnight", cx);       // palette + dock globals (returns bool)
lace_gpui::skin::apply_base("midnight", cx);  // + LaceStyle flat widget layer
```

`skin::apply` and `skin::apply_base` return `false` for an unknown preset name
and leave the running theme alone.

If the app also uses `lace-widgets`, install its style as well:

```rust
lace_widgets::install_preset("midnight", cx);
```

One central font scale grows or shrinks every widget's text and control
height, and the kit theme's font size (its rem) with it. Styles installed
later are drawn at it too:

```rust
lace_widgets::set_font_scale(1.25, cx);         // clamped to FONT_SCALE_RANGE (0.75..=2.0)
lace_widgets::font_scale(cx);                   // 1.25
lace_widgets::with_font_scale(zoom, form)       // element drawn as if the scale were `zoom`
lace_widgets::with_accent(rgba, form)           // element with a scoped accent colour
```

## Themes (no gpui needed)

| Call | Result |
|---|---|
| `lace_gpui::themes::ALL` | `[&ThemeSpec; 37]`, dark to light within each group |
| `lace_gpui::themes::GROUPS` | `[(group name, &[&ThemeSpec])]` for menus |
| `lace_gpui::themes::by_name("Tokyo Night")` | `Option<&'static ThemeSpec>`; ignores case, and `-` or a space counts as `_` |
| `lace_gpui::build(spec)` | `Tokens`, already contrast-enforced |
| `lace_gpui::spec_from_hex(name, base, accent, text, surface, border)` | Builds a `ThemeSpec` from hex seeds |
| `lace_gpui::audit(&tokens)` / `enforce(&mut tokens, ..)` | The contrast / separation rulebook |
| `lace_gpui::color::contrast_ratio(a, b)` | The WCAG ratio |
| `lace_gpui::color::mix(a, b, t)` | Mixes two colours in OKLab |
| `lace_gpui::LACE_VERSION` | The ported Lace release (`"0.9.7"`) |

Theme names:

| Group | Names |
|---|---|
| Basics | `midnight` `dark` `mocha` `slate` `caramel` `neutral` `cream` `light` |
| Basics Neo | the Basics names with a `_neo` suffix |
| Editor Classics | `dracula` `monokai` `nordic` `catppuccin` `tokyo_night` `solarized_dark` `solarized_light` |
| Neon | `cyberpunk_neon` `neon_dusk` |
| Edge Treatments | `cyberpunk_edge` `violet_haze` `midnight_haze`, each also with `_neutral` and `_light`; `slate_amber_dark` `slate_amber` `slate_amber_light` |

## Applying a theme (`skin`)

| Call | What it does |
|---|---|
| `skin::apply(name, cx) -> bool` | Applies the palette and dock globals (`WidgetStyle::Theme`) |
| `skin::apply_base(name, cx) -> bool` | Also applies LaceStyle's flat widget layer (`WidgetStyle::LaceBase`) |
| `skin::apply_styled(name, WidgetStyle, cx) -> bool` | Applies the theme with the chosen widget layer |
| `skin::apply_spec(&spec, cx)` / `apply_spec_styled(&spec, style, cx)` | Applies a `ThemeSpec` you own |
| `skin::apply_next(current, cx) -> &'static str` | Applies the next preset in `ALL` and returns its name |
| `skin::apply_next_styled(current, style, cx)` | `apply_next`, keeping the widget layer |
| `skin::apply_overrides(&base, &overrides, cx) -> Published` | Applies a base spec plus sparse role overrides |
| `skin::apply_overrides_styled(&base, &overrides, style, cx)` | Same with a chosen widget layer |
| `skin::apply_theme_json(json, None, cx)` | Parses one theme file and applies it; returns `Published` or a `ThemeJsonError` value |
| `skin::apply_tokens(&mut theme, &t)` | Writes tokens into a `Theme` only; installs no globals |
| `skin::tab_edges(&t)` | Derives a `TabEdgeStyle` |
| `skin::sidebar_style(&t)` | Derives a `SidebarStyle` |
| `skin::drop_overlay_style(&t)` | Derives a `DropOverlayStyle` |
| `skin::dock_chrome(&spec)` | Derives gpui-kit's `PanelStyle` |
| `skin::theme_set_json()` / `skin::theme_json(&spec)` | Exports the presets / one preset as Lace-flavoured JSON |
| `skin::hsla(rgba)` | Converts a `Tokens` colour to an `Hsla` |
| `skin::scrollbar_mode(Scrollbar)` | The gpui-kit scrollbar mode a scrollbar setting maps to |

Every `apply*` call installs the three dock globals and refreshes windows. To
override one after the theme is applied, call `TabEdgeStyle::install(..)`,
`SidebarStyle::install(..)` or `DropOverlayStyle::install(..)`. To read the
current value, call `::current(cx)` on the same type.

`Published` carries `spec`, `tokens` and the `OverrideReport` produced by
`overrides::resolve`. A host that builds its own palette from the same theme
(for example `lace-widgets`) should use both halves from it so the palettes
agree.

### Appearance settings

These live on the app, carry across later theme changes and repaint open
windows immediately:

| Call | What it does |
|---|---|
| `skin::modern_look(cx)` / `skin::set_modern_look(on, cx)` | Optional modern look: more vibrant/stronger palette, raised control fills and elevation shadows |
| `skin::pill_tabs(cx)` / `skin::set_pill_tabs(on, cx)` | Draw dock tabs, sidebar rail buttons and `lace-widgets` tabs as separate pills; independent of modern look |
| `skin::pill_radius(cx)` / `skin::set_pill_radius(option, cx)` | Optional pill corner-radius override in px; `None` follows the theme |
| `skin::shadow_scale(cx)` / `skin::set_shadow_scale(strength, blur, cx)` | Global shadow opacity and blur multipliers, mirrored by `lace_widgets::style::install` |
| `skin::elevation_shadows(Elevation, is_light, extra, cx)` | Theme-scaled modern elevation shadows for `Raised`, `Card` or `Overlay` |
| `modern::vibrant(rgba)` / `stronger(fg, surface)` | The colour adjustments behind the modern look |
| `modern::shadow(level, is_light)` / `box_shadows(level, is_light)` | Raw elevation shadow layers |

To override one dock global manually, call its `::install(style, cx)`.
`WidgetStyle` has `Theme` ("Theme only") and `LaceBase` ("Lace style").

## Theme files and role overrides

Two input shapes go through `theme_json`: Lace's own spec form (a theme name
and/or seeds plus spec knobs) and gpui-kit's `ThemeConfig` / `ThemeSet`
(`{"themes":[…]}`) form. Errors are values, never panics.

```rust
let specs = lace_gpui::theme_json::parse(text)?;       // Vec<ThemeSpec>
let one = lace_gpui::theme_json::parse_one(text)?;     // ThemeSpec
let json = lace_gpui::theme_json::spec_json(&spec);    // every field written
let set = lace_gpui::theme_json::theme_set_json(&lace_gpui::themes::ALL);
let published = lace_gpui::skin::apply_theme_json(text, None, cx)?;
```

Role overrides are a sparse `role -> colour` map on top of a resolved theme:

```rust
let overrides = lace_gpui::overrides::ThemeOverrides::parse(
    r#"{"base":"midnight","accent":"#ff9a00","border":"#3a3a3a"}"#,
)?;
let (theme, tokens, report) =
    lace_gpui::overrides::resolve(lace_gpui::themes::by_name("midnight").unwrap(), &overrides);
let published = lace_gpui::skin::apply_overrides(
    lace_gpui::themes::by_name("midnight").unwrap(),
    &overrides,
    cx,
);
```

Each override is written through the rulebook's shared token lists, checked
against the resolved palette and corrected only within `EXPLICIT_MAX_DE`.
`OverrideReport` reports corrected roles and parse problems; roles Lace
derives from other seeds are rejected and listed with reasons in
`overrides::UNSUPPORTED`.

## Markdown (Mordant integration)

The native Markdown stack is opt-in: the default parser stays GPUI's existing
`markdown-rs` (`MarkdownBackend::Native`). `lace-markdown` is pure and
GPUI-free; `lace-markdown-gpui` adds the GPUI views and renderers. See
[ARCHITECTURE.md](ARCHITECTURE.md#markdown-stack-mordant-integration) for the
data and theme flow.

### Enabling features

```toml
[dependencies]
# GPUI desktop surface; needs one backend feature (`gpui-fast` recommended).
lace-gpui = { version = "0.5", features = [
    "gpui-fast", "mordant", "mordant-tree-sitter", "mordant-diagram",
] }

# Pure headless services: no GPUI, gpui-kit or backend needed.
lace-gpui = { version = "0.5", features = ["mordant-export", "mordant-harness"] }
```

| Feature | Needs GPUI | Adds |
|---|---|---|
| `mordant` | yes (`gpui-kit` + backend) | Opt-in Mordant backend, `MarkdownView`/`ChatMarkdown`, shared code/math/frontmatter support, and `src/syntax.rs` highlight-theme derivation; default `markdown-rs` behavior is unchanged |
| `mordant-syntect` | yes | `mordant` + gpui-component's Syntect fallback highlighter and `lace-markdown/syntect` conversion/import |
| `mordant-tree-sitter` | yes | `mordant` + gpui-component's preferred Tree-sitter highlighter with the explicit core language set: `rust`, `json`, `toml`, `yaml`, `markdown`, `markdown_inline`, `bash`, `python`, `javascript`, `typescript`, `tsx`, `diff`, `html`, `css` (no all-grammars feature) |
| `mordant-diagram` | yes | `mordant` + pure `lace-markdown/mermaid` + lazy cached Mermaid SVG cards for closed `mermaid` fences; no diagram parser extension |
| `mordant-export` | no | `lace-markdown/html-export`: pure HTML export, raw HTML/URL policy, CJK line-break strategies, palette-derived highlight/diagram themes |
| `mordant-harness` | no | `lace-markdown/harness`: pure outline, lint/fix and chunk helpers |

When both `mordant-tree-sitter` and `mordant-syntect` are enabled,
Tree-sitter wins and Syntect highlighting is not used. Deferred extensions
(definition lists, fenced divs, alerts, sub/superscript, emoji, link
attributes and extra grammars) are not compiled.

### `MarkdownView` builder

`MarkdownView` is a `RenderOnce` builder around `TextView`/`TextViewState`.
`new`/`mordant` default to `MarkdownBackend::Mordant`, `MordantOptions::default()`
(core + GFM + frontmatter + footnotes + math; raw HTML literal, linkify off),
the shared Lace code style and `MediaPolicy::default()`.

```rust
use gpui_kit::base::text::{MarkdownBackend, MordantOptions, TextViewStyle};
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::prelude::*;
use lace_gpui::markdown::{MarkdownView, MediaPolicy};

let view = MarkdownView::new("doc", source)
    .backend(MarkdownBackend::Mordant) // or MarkdownBackend::Native
    .options(MordantOptions::default()) // or MordantOptions::core_only()
    .gfm(true)
    .frontmatter(true)
    .footnotes(true)
    .math(true)
    .raw_html(false) // keep raw HTML literal
    .linkify(false) // bare-URL autolinking opt-in
    .media_policy(MediaPolicy::default())
    .trusted_document(false)
    .compact_frontmatter(false)
    .style(TextViewStyle::default()) // omit to derive from the active theme
    .code_block_actions(|block, window, cx| {
        lace_gpui::markdown::render_code_block_actions(block, window, cx)
    });

// Reuse a standalone state for streaming, or render it through this builder:
let state = view.create_state(cx);
let text_view = view.render_state(&state, cx);
let style = view.resolved_style(cx.theme());
```

| Method | Notes |
|---|---|
| `MarkdownView::new(id, source)` / `mordant(id, source)` | `RenderOnce` builder; defaults to Mordant and `MordantOptions::default()` |
| `.backend(MarkdownBackend)` / `.options(MordantOptions)` / `.mordant_options(..)` | Parser backend and options (`MarkdownBackend`/`MordantOptions` re-exported through `gpui_kit::base::text`); backend is fixed when a state is created |
| `.gfm(bool)` `.frontmatter(bool)` `.footnotes(bool)` `.math(bool)` `.raw_html(bool)` `.linkify(bool)` | Toggle individual `MordantOptions` fields; defaults: first four on, `raw_html` and `linkify` off |
| `.media_policy(MediaPolicy)` / `.trusted_document(bool)` | Shared link/image policy; `trusted_document(true)` selects `MediaPolicy::trusted()`, `false` resets the default |
| `.link(f)` / `.image_source(f)` | Policy-filtered overrides: blocked inputs never invoke the callback, and returned link URIs / structured image resources are validated against `MediaPolicy` (opaque `ImageSource::Custom`/preloaded payloads are callback-owned) |
| `.image_resource(f)` | Structured image rewrite returning a GPUI `Resource`; both input URI and returned resource location are validated, and blocked inputs never call `f` |
| `.link_unfiltered(f)` / `.image_source_unfiltered(f)` | Explicit full overrides that bypass policy (caller is the trust boundary) |
| `.style(TextViewStyle)` / `.resolved_style(&Theme)` | Override or inspect the `TextViewStyle`; by default derived from Lace theme tokens |
| `.compact_frontmatter(bool)` | Compact chat card (first three entries plus hidden count, with keyboard-accessible Show all and Fields/Source toggles); viewer card is expanded |
| `.code_block_actions(f)` / `.code_block_highlighter(f)` | Custom per-block actions element or highlighter `Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)>` |
| `.document_extensions(DocumentExtensionRegistry)` | Replace the native registry for opaque `frontmatter`/`math.*`/`html.*` nodes |
| `.selectable(bool)` `.selection_format(SelectionFormat)` `.scrollable(bool)` `.max_lines(usize)` | Selection, copy format and layout controls forwarded to `TextView` |
| `.on_link_click(f)` `.on_task_toggle(f)` `.on_selection_change(f)` `.motion(TextViewMotion)` | Interaction callbacks/policies |
| `.inline_code_style(..)` `.list_style(..)` `.blockquote_style(..)` | Per-element `StyleRefinement` extras |
| `.create_state(&mut App) -> Entity<TextViewState>` / `.render_state(&state, &mut App) -> TextView` | Standalone state creation and rendering with this builder's style/extensions/policy |

`MarkdownView`'s keyed state identity includes the view id, backend and every
`MordantOptions` parser field: changing parser settings reinitializes the
state, while source updates with the same settings retain it. Style, media
policy, extension registry and callbacks update the existing state in place.

`MediaPolicy` methods: `trusted()`, `allow_link_scheme(s)`,
`allow_image_scheme(s)`, `allow_fragments(bool)`, `allow_relative_links(bool)`,
`allow_relative_images(bool)`, `allows_link(url)`, `allows_image(url)`,
`is_trusted()`. Defaults allow `http`/`https`/`mailto` and `#fragment` links
and `http`/`https` images; blocked links render as plain text and blocked
images produce no image source.

### Chat, segments and streaming

`ChatMarkdown` keeps one `TextViewState` per Markdown segment so streaming
only reparses the active segment; native segments are rendered outside the
Markdown parser.

```rust
use gpui_kit::prelude::*;
use lace_gpui::markdown::{ChatMarkdown, NativeSegment, StatusTone};

let mut chat = ChatMarkdown::new(); // compact frontmatter + Mordant defaults
chat.push_delta("# Answer\n\n", cx);
chat.push_delta("Streaming **Markdown**", cx);
chat.push_native(NativeSegment::tool_call("search", "query=rust"));
chat.push_delta("\n\nDone.", cx);

let states = chat.markdown_states(); // Entity<TextViewState> per Markdown segment
let view = chat.render(cx);         // column AnyElement
```

| Item | Notes |
|---|---|
| `ChatMarkdown::new()` / `with_options(MordantOptions, compact_frontmatter)` | Defaults to Mordant, `MordantOptions::default()` and compact frontmatter |
| `push_delta(delta, cx)` / `push_markdown(delta, cx)` | Append to the trailing Markdown segment or start one after a native segment |
| `set_markdown_source(source, cx)` | Replace/prefix-extend the trailing Markdown segment; starts a new segment if the last is native |
| `push_native(NativeSegment)` | Append a native segment, splitting Markdown segments |
| `message()` / `segments()` / `source_len()` / `markdown_states()` / `markdown_state(i)` / `render(cx)` | Read the model/state entities or render the column |
| `ChatMessage` / `ChatSegment` | Pure ordered-segment model with UTF-8 `range_in_message`; `ChatSegment::{Markdown { source, range_in_message }, Native { segment, range_in_message }}` |
| `NativeSegment::thinking(text)` `.tool_call(name, summary)` `.diff(path, unified_diff)` `.attachment(name, detail)` `.status_chip(label, StatusTone)` | Built-in native cards; `new(kind, plain_text, renderer)` builds a custom one; `StatusTone::{Neutral, Info, Success, Warning, Error}` |
| `NativeSegment::accessibility_label(label)` / `kind()` / `plain_text()` / `accessible_label()` / `render(window, cx)` | Native segments never enter Markdown parsing; each renders in an accessible `Role::Group` with its stored label or plain-text fallback |

### Syntax palette and imported themes

With `mordant`, every `skin::apply*` call derives a contrast-checked
`SyntaxPalette` from the resolved Lace `Tokens` and installs the bridged GPUI
`HighlightTheme` before `Theme::sync_base`. The helpers are also public:

```rust
use gpui_kit::base::text::TextViewStyle;

let tokens = lace_gpui::build(lace_gpui::themes::by_name("midnight").unwrap());
let palette = lace_gpui::syntax::palette_for_tokens(&tokens);
let json = lace_gpui::syntax::highlight_theme_json_value(&tokens, "Lace midnight");
let installed = lace_gpui::syntax::try_highlight_theme_for_tokens(&tokens, "Lace midnight")?;
let mut theme = gpui_kit::component::theme::Theme::default();
lace_gpui::syntax::install_highlight_theme(&mut theme, &tokens, "midnight");
```

The pure conversion and import APIs live in `lace_markdown::theme`:

```rust
use lace_markdown::theme::{import, syntect, zed};

let syntect_theme = syntect::palette_to_syntect(&palette);
let (syntect_theme, report) = syntect::palette_to_syntect_with_report(&palette);
let (palette, report) = import::from_syntect_theme(&syntect_theme);
let (palette, report) = import::from_tmtheme_str(xml)?;       // feature `syntect`
let (palette, report) = import::from_vscode_jsonc(text)?;     // feature `vscode-jsonc`

let zed_theme = zed::palette_to_highlight_theme(&palette, "Lace", zed::Appearance::Dark);
let json = zed_theme.to_json_value();
let parsed = zed::highlight_theme_from_json_value(&json)?;
let round_trip = zed::highlight_theme_to_palette(&parsed);
```

`ConversionReport` records `dropped_token_backgrounds`, `weights_collapsed_to_bold`,
`inferred_roles`, `defaulted_gpui_only_roles` and `warnings`, with `is_empty()`
and merge helpers. Imported palettes are session-only/in-memory for now; they
are not yet persisted in `ThemeSpec`/`ThemeOverrides`.

### Pure headless export and harness

`lace-markdown` is GPUI-free; export lives behind feature `html-export` and
the harness behind `outline`/`lint`/`chunker` (or the `harness` union).

```rust
use lace_markdown::{
    ChunkerOptions, HtmlExportOptions, LineBreakStrategy, LintOptions, OutlineOptions,
    RawHtmlPolicy, MarkdownFeatures, chunk, fix_lint, lint, outline, render_html,
};
use lace_markdown::theme::palette::SyntaxPalette;

let palette = SyntaxPalette::default(); // or a Lace/palette-derived SyntaxPalette
let options = HtmlExportOptions::default()
    .with_raw_html(RawHtmlPolicy::Escape)
    .with_line_break_strategy(LineBreakStrategy::CssText3)
    .with_features(MarkdownFeatures::default())
    .with_highlighting(true)
    .with_diagrams(true)
    .with_trusted_media(false);
let html = render_html(source, &palette, &options)?;

let headings = outline(source, &OutlineOptions::default())?;
let diagnostics = lint(source, &LintOptions::default())?;
let fixed = fix_lint(source, &LintOptions::default(), Some("rust"))?;
let chunks = chunk(source, &ChunkerOptions::default())?;
```

When the root crate features `mordant-export` / `mordant-harness` are enabled,
`lace_gpui::markdown` re-exports the pure helpers (`render_html`,
`HtmlExportOptions`, `RawHtmlPolicy`, `LineBreakStrategy`, `ExportError`,
`MarkdownFeatures`, and the harness types/functions). `SyntaxPalette` and
`MediaPolicy` remain owned by `lace-markdown` (use
`HtmlExportOptions::with_trusted_media` or depend on `lace-markdown` directly
for custom `MediaPolicy`; under the GPUI `mordant` feature the surface
re-exports `MediaPolicy`).

- `MarkdownFeatures` defaults: `gfm`, `footnotes`, `frontmatter`, `math` true;
  `linkify` false; builders `.with_gfm/.with_linkify/.with_footnotes/.with_frontmatter/.with_math`
  and `core_only()`.
- `HtmlExportOptions`: `raw_html`, `line_break_strategy`, `features`,
  `highlighting`, `diagrams`, `media_policy`; builders include
  `.with_raw_html`, `.with_line_break_strategy`, `.with_features`,
  `.with_highlighting`, `.with_diagrams`, `.with_media_policy`,
  `.with_trusted_media`. Defaults use `RawHtmlPolicy::Escape`,
  `LineBreakStrategy::CssText3`, highlighting and diagrams on.
- `OutlineOptions`, `LintOptions` and `ChunkerOptions` all carry
  `MarkdownFeatures` via `.with_features(...)`; `LintOptions` also has
  `.with_disabled(...)`, `.with_enabled(...)` and `line_length`.
  `OutlineItem` has `level`, `title`, `range`; `LintViolation` has rule/name/
  message/line/column/range/severity/fixable; `LintFixResult` has `output`,
  `fixed`, `unfixable`, `remaining`; `MarkdownChunk` has `text`,
  `context_text`, `header`, `kind`, `range`.
- Closed, YAML-looking frontmatter at byte 0 is consumed; unclosed or
  non-YAML leading `---` stays ordinary Markdown so the body survives.
  Frontmatter delimiters require LF/CRLF lines, so bare-CR input remains
  ordinary text with no synthetic card or duplicate content.
- Headless escape/entity decoding is a single non-recursive pass shared with
  URL-policy destination checks; escaped entities stay literal. Generated
  footnote anchors/backlinks are exempt from `allow_fragments(false)`.
- Export math uses Lace's bounded KaTeX renderer (shared context, 64-entry
  FIFO cache, 16 KiB source / 256 KiB output caps; failures become escaped
  `katex-error` spans). Export theme registration calls Mordant 0.13's
  `register_syntect_theme` directly (no `.tmTheme` XML serialization), allows
  `MAX_REGISTERED_EXPORT_THEMES` (32) distinct palettes, then returns
  `ExportErrorKind::ThemeRegistration` while same-palette cache hits still
  succeed; registered entries persist in Mordant's process-global registry
  because 0.13 has no removal API. Export Mermaid diagrams use
  `mordant::diagram::render_mermaid_svg` for SVG generation and keep Lace's
  HTML wrapper because Mordant 0.13 still emits a stray closing `</div>`.
- Headless chunk ranges are AST/line-aware and preserve required indentation
  and reported block kinds when reparsed; link-reference definitions are
  skipped. Outline builds one line index per request.
- Panics from third-party parse/render are returned as `ExportError`/
  `HarnessError` (or `MermaidError`); excessive nesting returns the `Limit`
  kind before calling Mordant.

### Mermaid and math

- **Mermaid in GPUI (`mordant-diagram`):** `mermaid` fences remain ordinary
  `CodeBlock`s. Closed fences render asynchronously as SVG cards with a
  Diagram/Source toggle and Copy; open/streaming/invalid/oversized blocks stay
  highlighted source plus a subtle error marker. Rendering uses a bounded
  pending queue (64) with per-entity coalescing and at most two worker tasks,
  plus a bounded LRU keyed by source, palette and renderer schema version that
  stores one combined outcome/image payload per key (shared with live cards).
  Per-result SVG (`MAX_DIAGRAM_SVG_BYTES`, 2 MiB) and error-message
  (`MAX_DIAGRAM_ERROR_BYTES`, 1 KiB) caps reject or truncate oversized output.
  Theme changes invalidate cache entries, and live cards retain their current
  shared payload until replaced or dropped; no resvg/raster fallback is
  implemented.
- **Pure Mermaid (`lace-markdown` feature `mermaid`):**
  `lace_markdown::render_svg(source, &palette) -> Result<String, MermaidError>`
  returns bare `<svg>...</svg>` (no HTML wrapper). `render_svg_with_options`
  takes `MermaidRenderOptions` (`with_max_source_bytes`); `MermaidErrorKind`
  distinguishes `EmptySource`, `SourceTooLarge`, `Render` and `Panic`. Rendering
  delegates to published Mordant 0.13's `mordant::diagram::render_mermaid_svg`
  with Lace's Syntect theme bridge; `lace-markdown` has no direct
  `mermaid-rs-renderer` dependency, and Mordant's panic errors map to
  `MermaidErrorKind::Panic`.
- **Math in GPUI:** inline `$...$` and display `$$...$$` become opaque
  `math.inline`/`math.block` nodes; `lace_markdown_gpui::math` converts TeX on
  GPUI background tasks via a shared `KatexContext` and uncached `katex-rs`
  rendering, validates MathML with `roxmltree`, and lays out supported MathML
  natively in GPUI (`math_element`, `mathml_element`, `MathStyle`). A bounded
  keyed scheduler (`MAX_PENDING_MATH_CONVERSIONS` = 64, coalesced identical
  requests, `MAX_CONCURRENT_MATH_CONVERSIONS` = 2) and a 128-entry / 4 MiB
  validated layout-model LRU plus 16 KiB TeX / 256 KiB MathML caps bound
  retained work; live nodes retain their current model until replaced/dropped.
  Failure/unsupported elements fall back to literal TeX with a subtle marker
  (`literal_math_fallback`); no HTML/CSS/JavaScript is injected.

All math/diagram limits (`MAX_*`), `clear_math_cache`, `clear_diagram_cache`
and the math/diagram helper functions are re-exported from
`lace_gpui::markdown` when `mordant` is enabled (and from
`lace_markdown_gpui` directly).

## The dock (`geometry`)

```rust
use lace_gpui::geometry::{DockGeometryStyle, GeometryDockSkin};

let style = DockGeometryStyle::new()
    .gap(px(8.))
    .gap_outer(px(6.))
    .panel_radius(px(10.))
    .outline(OutlineStyle::themed(px(1.)));
let (area, skin) = GeometryDockSkin::dock_area("main", None, style, window, cx);
```

`DockGeometryStyle` builder methods:

| Method | Sets |
|---|---|
| `.gap(px)` / `.gap_background(hsla)` | Split seams and channels between dock regions; their colour |
| `.gap_outer(px)` | Inset from the window frame |
| `.panel_radius(px)` | Pane radius; use `cx.theme().radius_lg` for the theme's own |
| `.outline(OutlineStyle::themed(px))` or `OutlineStyle::new(color, px)` | Pane outline |
| `.shadow(ShadowSpec::new(color, offset, blur).spread(px))` | A drop shadow |
| `.glow(GlowSpec::new(color, blur).spread(px))` | A glow |
| `.splitter(\|s\| s.thickness(px).length(SplitterLength::Percent(f) \| Pixels(px) \| Insets { start, end }).cap(SplitterCap::Flat \| Rounded).colors(SplitterColors::default().idle(..).hovered(..).pressed(..).dragging(..)).grow(Duration))` | The splitter |

`DockGeometryStyle::default()` reproduces the stock gpui-kit look.

Methods on the skin:

| Call | What it does |
|---|---|
| `skin.set_style(style, cx)` / `skin.style()` | Restyles live / reads the style |
| `skin.set_panel_effect(panel_id, PanelEffect { shadow: Some(..), glow: Some(..) }, cx)` | Gives one panel its own effect |
| `skin.clear_panel_effect(panel_id, cx)` | Removes that effect |
| `skin.set_close_button_visible(true, cx)` | Shows the close box on dock tabs |
| `skin.set_pin_target(..)` | Wires the pin button; `Sidebars::new` calls this for you |
| `skin.dock_skin()` | The stock `DockSkin` underneath |

## Sidebars (`sidebar`), bands (`edge_bands`)

```rust
let sidebars = cx.new(|cx| {
    let mut s = lace_gpui::sidebar::Sidebars::new(area.clone(), &skin, cx);
    s.pinnable(&panel_entity, Some(icon)); // once for each panel that may be pinned
    s.key(panel_id, "navigation");         // host key used in saved layouts
    s
});
// Render `sidebars`, not `area`. It owns the rails and the bands.
```

| Call | What it does |
|---|---|
| `s.pin(panel_id, at: Option<Point>, window, cx)` | Moves a panel into the sidebar for its dock, or the nearest rail for a centre panel |
| `s.unpin(panel_id, window, cx)` | Puts the panel back into the group it came from |
| `s.open(panel_id, peek, window, cx)` | Slides the panel out; `peek = true` hides again when the pointer leaves |
| `s.close_overlay(cx)` | Slides the open overlay back in |
| `s.is_pinned(panel_id)` | Whether the panel is in a sidebar |
| `s.dock_at(..)` | Docks a pinned panel at a drop target; dragging a rail tab calls this |
| `s.set_focus_behavior(SidebarFocus, cx)` / `s.focus_behavior()` | Sets / reads the focus mode |
| `s.key(panel_id, key)` / `s.key_of(panel_id)` / `s.keyed_panel(key)` | Host keys for saved layouts |
| `s.save(cx)` / `s.restore(&state, &mut resolve, window, cx)` | Sidebar persistence (`SidebarsState`, `RestoreReport`) |
| `s.adopt(cx, \|name, id\| ..)` | Offers panels rebuilt by `DockArea::load` for pinning |
| `s.missing()` / `s.forget_missing(key, cx)` / `s.replace_missing(key, view, cx)` | Missing saved entries |
| `s.save_bands(cx)` / `s.load_bands(state, window, cx)` | Full-width top/bottom bands (`DockBandsState`) |
| `s.band_area(edge)` / `s.band_pane_bounds(edge, panel, cx)` | The band's dock and last painted group bounds |
| `s.set_panel_radius(option, cx)` | Override the slide-out panel's corner radius |

`SidebarFocus` modes (`SidebarFocus::ALL`, `.label()`):

| Variant | Label | On open | On close |
|---|---|---|---|
| `TakeAndRestore` (default) | Take Focus & Restore | Focuses the panel | Restores the previous focus unless the user moved it |
| `TakeOnly` | Take Focus Only | Focuses the panel | Leaves focus alone |
| `NoTransfer` | No Focus Transfer | Leaves focus alone until the panel is clicked | Leaves focus alone |

Mouse and keyboard: hover a rail tab to peek, click to open or close, Escape
or a click outside to close, the title-bar pin button to pin/unpin, and drag
a rail tab onto a dock to dock it there.

`edge_bands` defines `BandEdge::{Top, Bottom}`, `DockBandState` and
`DockBandsState`; the bands themselves are created on demand by `Sidebars`
from drop targets or `load_bands`.

## Tab strip, floating panes, icons, restore

| Item | Notes |
|---|---|
| `edge_tabs::TabEdgeStyle` | Fields: `rule`, `rule_color`, `rule_focus`, `outline`, `outline_color`, `outline_active`, `indicator` (`TabIndicator::{None, Top, Bottom}`), `indicator_width`, `indicator_color`, `radius`, `height`, `dimming`, `outline_unfocused`, `below_title`, `frame_focus`, `frame_width`, `frame_radius`, `panel_bg`, `pill`, `pill_radius`. `draws_tabs()` is true when Lace's strip replaces the stock one; `has_rule()` and `bar_height()` are helpers |
| Tab metrics | lead 8, 4 before the close box, close box 24, tail 5, 3 between tabs (private consts in `edge_tabs.rs`) |
| `floating::FloatingPane::new(panel, size)` | The in-flight drag preview drawn at `FLOAT_OPACITY` (0.88); `FALLBACK_SIZE` is the size when the docked size is unknown |
| `floating::FloatingLayer` | Real floating panes kept out of the dock: `new(area)`, `with_sidebars(sidebars)`, `floatable(panel, key)`, `adopt(..)`, `float(key, position, size, window, cx)`, `float_view(..)`, `dock(key, window, cx)`, `save()`, `restore(&state, &mut resolve, window, cx)`, `missing()`, `replace_missing(..)`, `forget_missing(..)` |
| `floating::FloatingPanesState` | Saved floating entries: `version`, `entries: Vec<FloatingPaneState>`; each entry has `key`, `position`, `size` and optional `home` |
| `floating::drop_overlay(indicator, cx)` | Lace's five-target drop cross, styled by `DropOverlayStyle` |
| `restore::track(panel)` | Records how to remove a panel rebuilt by a registry; call it in every panel builder |
| `restore::DockSpot` | A restart-safe group address (`placement`, optional `band`, split `path`, tab index); `DockSpot::of(area, panel)`, `.group(area)` |
| `restore::group_path(tree, node)` / `resolve_group(tree, path)` | Pure helpers used by saved spots |
| `placeholder::MISSING_PANEL_NAME` | Panel name used by the dock placeholder (`"lace.missing_panel"`) |
| `placeholder::MissingPanel` | A saved dock panel this build cannot construct; `for_state(state, cx)` / `for_key(key, cx)` preserve the saved `PanelState` through `dump` |
| `placeholder::missing_panel_view(title, detail, cx)` | The equivalent body for a rail or floating missing entry |
| `dock_icons::DockIcon::*.icon()` | Lace's embedded tabler dock icons; `DockIcon::svg()` / `.stem()` are also public |
| `dock_icons::tab_label(icon, label)` | A tab label with an icon |
| `dock_icons::set_tab_icon(&panel, Some(icon), cx)` | An icon before the `tab_name` of a panel, on dock tabs, sidebar tabs and slide-outs; `None` takes it off. `tab_icon(panel_id, cx)` reads it |
| `icons::register(IconSet::from_static("app", ICONS), cx)` | The named icon provider. `icons::lookup("undo", cx)` takes a bare stem (first registered set that has it; `lace-dock` is always last) or `"set/stem"`. `IconSet::from_dir` reads a folder. `icons::element(svg, size, color)` draws an SVG mask |

## Widgets

| Item | Notes |
|---|---|
| `base_style::BaseStyle` | `from_tokens(&t)` / `from_spec(&spec, &t)`, `.with_depth_scale(f)`, `.apply(&mut theme, &t)`; adds LaceStyle's flat outlines, state steps, scrollbar/slider mixes and a shallow depth pass |
| `button::GlowButton` | `Button::new(..).primary().glow("id", disabled, window, cx)` adds hover and press halos; `.glow_hover("id", disabled, glow)` adds a hover-only halo with no wrapper |
| `lace_widgets::style::install(style, cx)` | Installs/swaps the widget style live; `install_preset(name, cx)` picks a curated preset |
| `lace_widgets::style::LaceStyle` | Global style: active/disabled palettes, status colours, radii, font sizes and scale, scrollbar geometry, `outline_strength`, `field_outline`, `splitter_length`, `shadow_strength`, `shadow_blur`, `popup_shadow`, `modern_look`, `pill_tabs`, `pill_radius` |
| `lace_widgets::style::ActiveStyle` | `cx.lace()` returns the active (or scoped) `&LaceStyle`; a panicking call if none is installed |
| `lace_widgets::style::LaceStyle::preset(name)` / `LaceStyle::new(spec, &tokens)` | Build from a curated name or resolved theme |
| `lace_widgets::style::FONT_SCALE_RANGE` | `(0.75, 2.0)`; `set_font_scale` scales both `LaceStyle` and gpui-kit's rem |
| `lace_widgets::style::with_font_scale` / `with_accent` | Scoped style overrides; the returned `FontScaled` adds no layout node |
| `lace_widgets::glyph` | Vector glyphs and `Dir`; `paint_polyline`, `paint_line`, `paint_polygon`, `paint_arc`, element constructors |
| `lace_widgets::controls` | `PushButton`, `ToolButton`, `ButtonRow`, checks/radios, switches/segmented/rating, `LineEdit`/`TextEdit`/`SpinBox`/`ComboBox`, `Slider`/`DynamicSlider`/`Dial`/`ProgressBar`/`ProgressRing`, menus (`Menu`, `MenuAction`, `MenuEntry`, `MenuNav`, `MenuHover`), tabs (`TabBar`, `TabWidget`), `GroupBox`, `CollapsibleGroupBox`, `ToolBox`, `Splitter`, `ScrollArea`, status widgets |
| `lace_widgets::controls::CollapsibleGroupBox` | `new("id", "Title").default_open(false).child(..)`; click/Space/Enter toggles; `.open(bool)` + `.on_toggle(..)` make it controlled |
| `lace_widgets::controls::DynamicSlider` | `new("id", v).range(DynamicRange::new().percent(0.5).min_span(1.).limits(0., 1e3).step(0.).decimals(1)).show_limits(true).on_change(..)`; limits follow the value and re-centre on release |
| `lace_widgets::controls::Menu` | `new("id", entries, nav).header(..).max_height(h).on_hover(\|path, w, cx\| ..).on_activate(\|path, w, cx\| ..)`; entries support icons, shortcuts, checks/radios, submenus, tooltips (`MenuAction::tooltip`: beside the menu, on hover, greyed-out items too) and embedded `QWidgetAction`-style widgets (`MenuEntry::widget`) |
| `lace_widgets::controls::MenuHover` | When submenus open under the pointer: `hover.enter(&mut nav, path)` from `on_hover`, then `hover.settle(&mut nav, &entries, wait, x)` once `wait.after()` has passed, again while it returns a `MenuWait`; `cancel()` when the menu opens |
| `lace_widgets::icons::named("undo", cx)` | A registered icon as a widget `Icon` |
| `lace_widgets::controls::ProgressBar::fill(rgba)` | Paints the fill in your colour instead of the style's (enabled bars only) |
| `lace_widgets::dynamic_button`, `lace_widgets::edge` | Older gpui-kit-skin helpers (`DynamicButton`, `edge_color`, `edged`, `hover_fill`, `on_fill`, `press_fill`) |

### Item views and delegates (`lace_widgets::views`)

`ItemView::new(&model, Mode::{List, Tree, Table}, cx).column(ix, Column::fixed(w).delegate(..))`

| Delegate | Cell value | Editor / rendering |
|---|---|---|
| `Text` (default) / `ReadOnly` | any | Text; `Text` edits in place on double-click or F2; `ReadOnly` never edits |
| `number(min, max, step, decimals)` | number | Spark spin-box editor |
| `choice([..])` | text | Combo-box editor |
| `Check` / `Switch` | bool | Check box / switch, toggled in place |
| `toggle("label")` | bool | Checkable push button |
| `Radio` | bool | Radio button; choosing a row clears the column's sibling rows |
| `slider(min, max, step, decimals)` | number | Slider dragged in place with the value beside it |
| `dynamic_slider(DynamicRange)` | number | `DynamicSlider` in place with the value beside it |
| `Progress(max)` | number | Progress bar with a percentage that reads on fill and track |
| `button("label", \|node, w, cx\| ..)` | — | Push button in every row |
| `custom(\|cell_ctx, w, cx\| ..)` | any | Anything; `CellCtx` gives the node, column, value, selection and style |

The slider delegates keep an integer cell an integer; in-place edits emit
`ModelEvent::Edited`. `ItemView` also supports grid/header/alternating row
options, pinned columns, sorting, extended selection, resizable columns, cell
delegates and keyboard navigation.

### Lazy tables

`ItemModel::lazy_table(headers, rows)` is a read-only table that knows only
its size. As the view draws rows it lacks, it emits
`ModelEvent::FetchRows { first, count }` (whole chunks, a page either side of
what shows); answer with
`model.update(cx, |m, cx| { m.fill_rows(first, rows); cx.notify() })`. Rows
not filled yet draw empty.

| Call | Does |
|---|---|
| `.fetch_chunk(n)` / `.cache_limit(n)` | Rows asked for at once (256) / rows kept (20,000; farthest from the last fill go first) |
| `reset_rows(n)` | New data: `n` rows, cache dropped, view keeps its scroll |
| `forget_pending()` | A fetch failed: the view asks again |
| `is_lazy()` / `is_loaded(row)` / `cells(id)` | What the model is and holds |

A lazy table never sorts, and a row's `NodeId` is its index.
`cargo run -p lace-widgets --example lazy_table` shows ten million rows.

### Agent widgets (`lace_widgets::agent`)

Generic agent / workbench building blocks with no agent or contract
dependency. Each widget is driven by host callbacks or events over a plain,
window-free model (`TranscriptModel`, `ComposerModel`, `DecisionRequest`).

| Item | Notes |
|---|---|
| `TranscriptView` | `new("id", cx)`; append with `push_message(role, text, cx)`, `push_tool_call`, `push_citations`, `push_status` and `prepend_history`; stream with `append_delta(id, delta, cx)` and `finish(id, cx)`. Append-only virtualised `list` with tail following; rows keep stable `EntryId`s. `ChatMarkdown` bodies with the opt-in `lace-widgets/markdown` feature, plain text with CommonMark-style fenced blocks (`split_fences`) otherwise; `.markdown(false)` forces plain text |
| Tool output | `set_tool_output(id, ToolOutput::inline(..) / ::offloaded(preview, size, mime, blob), cx)`. Above 4 KiB (`PREVIEW_BYTES`) a folded row shows the preview; expanding emits `TranscriptEvent::FetchChunk` / calls `.on_fetch(..)`, deferred outside render, asking for 256 KiB (`CHUNK_BYTES`) chunks answered with `supply_chunk` / `supply_chunk_for`; hosts call `release_chunks` for far rows |
| `PromptComposer` | `new("id", window, cx)`; `.submit_key(SubmitKey::Enter / CtrlEnter)`, `.modes([..])`, `.rows(n)`, `.placeholder(..)`, `.allow_submit_while_running(bool, cx)`; `set_running`, `add_attachment` / `remove_attachment`, `set_mode`, `submit`, `restore(submission)`, `cancel`. Enter or Ctrl+Enter submits, Up/Down recalls history, Stop / Escape cancels while running |
| `DecisionCard` | `new("id", DecisionRequest::new(title).summary(..).preview(DecisionPreview::Diff(..) / ::DryRun(..)))`; `.allow_always(bool)`, `.disabled(bool)`, `.resolved(Some(decision))`, `.on_decide(\|decision, window, cx\| ..)`. Diff/dry-run previews scroll vertically; focused pending cards show a focus ring and accept `Y` / `N` / `A` (`decision_for_key`) |
| Pure helpers | `split_fences`, `preview_cut`, `valid_utf8_prefix`, `format_bytes`, `diff_line_kind`, `is_submit`, `History` |

## Visualization (`lace-viz` and `lace-viz-gpui`)

`lace-viz` has no GPUI dependency:

| Module | Contents |
|---|---|
| `lace_viz::d3` | Scales (`d3::scale`), ticks/time helpers, marching-squares contours, decimation (LTTB, min-max, viewport line/scatter, grid binning), hexbin, Delaunay/Voronoi, hierarchy, force layout, Sankey/chord and quadtree |
| `lace_viz::mesh` | `DataSet` structured/unstructured grids, `Field`, `CompositeDataSet`, `TimeSeries`, chunked surface extraction and allocation/grid/render limits |
| `lace_viz::scene3d` | `Scene`, `Actor`, `Camera`, `TransferFunction`, clipping planes, chunk preparation (`prepare::GpuChunk`), CPU `render`, `VolumeRenderer` / `raycast_volume`, `Player`, `legend`/colorbar drawing, `movie` frames and `retained` helpers. Feature `wgpu` adds `scene3d::gpu::{GpuRenderer, GpuScene, GpuTarget}` |
| `lace_viz::px` | Pure chart builders and resolved models/layouts for line, dual-axis, scatter, bar, area, histogram, heatmap, box plot, pie/donut, contour, isoline, treemap, violin, ridgeline, polar/radar, hexbin, density contour, sunburst, icicle, pack, tree/dendrogram, Voronoi, Sankey, chord, network, 3D line/scatter, 2D/3D mesh and surface, facet grids. Also colour scales (`ColorScale`, `ColorRange`), annotations (`ChartAnnotation`), layout helpers (`layout_frame`, `PixelScale`, `Rect`, `Tooltip`), `ChartInteraction`, `InteractionMode`, `InteractiveConfig`, `DualAxisInteraction` |

Pure `px` builder example:

```rust
let layout = lace_viz::px::line(&data)
    .x(|point| point.0)
    .y(|point| point.1)
    .title("signal")
    .layout(320.0, 200.0)?;
```

`dual_axis(&data).x(..).y(..).add_series(..).add_right_series(..).y2_label(..)`
resolves a `DualAxisModel` with `left_domain` / `right_domain` and
`active_axis: YAxisSide::{Left, Right}`. `DualAxisInteraction` tracks the
active axis: pan/zoom change X plus only that Y axis; clicking a series or an
axis line/ticks makes that axis active; fit/reset cover both.

`lace-viz-gpui` is the GPUI adapter:

| Item | Notes |
|---|---|
| `SceneView` | `new(scene, camera, presenter)`, `fitted(scene)`, `scene()` / `scene_mut()`, `camera()` / `camera_mut()` / `set_camera`, `orbit`, `dolly`, `pan`, `fit`, `set_presenter`, `presenter_description()`, `render_frame(w, h)`, `last_error()`; caches by `RenderKey` and paints through `Window::paint_image` or the shared `DynamicTexture` path |
| `ScenePresenter` | `frame(&scene, &camera, w, h)`, `present(..)`, `describe()`, `target()` (`PresentTarget::{Image, DynamicTexture}`); `CpuRaster` is the software fallback |
| `WgpuPresenter` (`wgpu`) | Offscreen wgpu 31 DX/Vulkan device, uploads `PreparedScene`/`GpuScene` and reads frames back; falls back to `CpuRaster` when no adapter or device is available; `.is_gpu()`, `.status()` |
| `SharedTexturePresenter` (`shared-texture`, Windows + `gpui-fast`) | Zero-copy D3D11/D3D12 shared-texture ring with write/read fences; falls back to `WgpuPresenter` then `CpuRaster`; `.is_shared()`, `.describe()` |
| Transport selection | The workbench's 3D View chooses CPU, wgpu and (on Windows) shared texture; the status line names the live transport (`3D view transport: ...`) |
| `LinePlot` | `new(PlotStyle::from_theme(theme))`, `add_series(name)`, `push(ix, x, y)`, `extend(ix, points)`, `set_capacity(ix, cap)`, `clear(ix)`, `x_domain`/`set_x_domain`, `y_domain`/`set_y_domain`, `set_x_scale_type`/`set_y_scale_type` (`PxScaleType::{Linear, Log}`), `set_show_points`, `set_series_color`, `set_series_stroke_width`, `set_interactive`, `set_show_crosshair`, `set_show_tooltip`, `set_style`, `grid`/`set_grid`, `fit_x`, `fit_all`, `reset_view`, `reset_x_axis`, `reset_y_axis`, `pan_pixels`, `zoom_at`, `interaction()`, `geometry(w, h)`, `drawn_points()`, `samples()`, `to_svg(w, h)` |
| `LinePlot` follow mode | `set_follow_window(Some(width))` pins the X viewport to the newest sample; `follow_window()`, `is_following()`. User pan/zoom pauses following; double-click, Fit or Reset resumes it |
| `px::BuildChart` | `builder.build(cx) -> Result<Entity<ChartView>, ChartError>`; implemented for every pure `px` builder including `FacetBuilder` via `facet_grid(rows, cols)` |
| `px::ChartView` | `new(model, cx)`, `model()`, `interaction()`, `interaction_mut()`, `scene_view()` (for mesh/surface/3D charts); paints with `PxStyle::from_theme(theme)`, hover tooltips/crosshairs, annotations, right-click chart menu, keyboard reset/navigation and mouse pan/box/axis zoom |
| `PlotStyle` / `PxStyle` | `from_theme(&Theme)` plus direct fields; `LinePlot` uses `PlotStyle`, other charts use `PxStyle` |

### Chart mouse model (2D `ChartView` and `LinePlot`)

| Input | Action |
|---|---|
| Plain left-drag or middle-drag | Pan |
| Shift + left-drag | Box zoom (left-to-right zooms in, right-to-left zooms out; minimum `MIN_BOX_ZOOM_PIXELS`) |
| Ctrl + left-drag | Continuous axis zoom around the press point |
| Wheel or pinch | Zoom around the pointer (`wheel_zoom_factor`, `pinch_zoom_factor`) |
| Double-click | Reset view |
| Right-click | Context menu: reset view/axis, zoom in/out, fit, tooltips, crosshair, copy values |
| On dual-axis charts | Pan/zoom change X plus the active Y axis; click a series or an axis line/ticks/label to activate it; Fit/reset apply to both |
| `Image` clipping | Lines, areas, points and SVG exports clip to the plot rectangle |

`ChartInteraction` exposes the state machine directly (`pan_by_pixels`,
`zoom_around_pixel`, `start_brush` / `update_brush` / `finish_brush`,
`start_axis_zoom` / `update_axis_zoom` / `finish_axis_zoom`, `reset_*`,
`update_hover_pixel`, `point_to_domain`, `domain_to_pixel`,
`apply_keyboard_action`, `zoom_back`, `is_zoomed`).

## Theme Studio

`theme-studio/` builds the `lace-theme-studio` binary:

```sh
cargo run -p lace-theme-studio
```

The window has an editor on the left and a live dock preview on the right.
The editor covers:

- base theme (all 37 presets), palette seeds with an OKLCH picker and live
  contrast warnings, `ThemeSpec` derivation controls and geometry;
- `LaceStyle` knobs (font scale, control height, splitters, field outline,
  scrollbar geometry, shadow strength/blur/popup shadow);
- every overridable role from `overrides::resolve`, with the corrected colour
  shown alongside;
- app profile: `modern_look`, `pill_tabs`, `pill_radius`, `widget_style`,
  dock geometry preset (`Flagship` / `Minimal` / `Stock`) with optional
  gap/outer/radius overrides, and `sidebar_focus`.

The preview dock uses `GeometryDockSkin` + `Sidebars`, `lace_widgets::install`
and `skin::apply_overrides_styled`, with Controls, Data, Chart and Gallery
panes plus a Palette panel pinned to the sidebar. Changes apply immediately;
undo/redo and per-section resets are available.

- **File menu:** New from built-in theme, Open (studio documents or plain
  theme JSON), Save / Save As, Export palette-only theme JSON.
- **Autosave:** the last session is written to
  `%APPDATA%\Lace\ThemeStudio\session.studio.json` (or
  `~/.config/lace-theme-studio/`) and restored at launch.
- **Document:** versioned JSON (`version`, `theme`, `overrides`, `style`,
  `app`); see `theme-studio/README.md` and
  `theme-studio/examples/sample.studio.json`.

## Commands

```sh
cargo run --release --features gpui-fast --example lace_workbench -- violet_haze
cargo run --features gpui-fast --example lace_workbench -- --selfcheck
cargo run --features gpui-fast --example dock_geometry
cargo run --features gpui-fast --example gallery
cargo run --features gpui-fast --example widgets
cargo run --features gpui-fast --example buttons
cargo run --example dump_tokens > tokens.json
cargo run -p lace-widgets --example lacestyle
cargo run -p lace-widgets --example lazy_table
cargo run -p lace-theme-studio
```

Add `--features gpui-fast,wgpu` for the offscreen GPU presenter, or
`--features gpui-fast,shared-texture` on Windows for the zero-copy path.

### Tests and checks

```sh
cargo test --workspace --features gpui-fast -j 4
cargo test --workspace --features gpui-fast,wgpu -j 4
cargo clippy --workspace --features gpui-fast
cargo check --all-targets --features gpui-fast
```

`cargo test -p lace-viz` runs the pure visualization tests without a
backend; `cargo test -p lace-viz --features wgpu` adds the GPU renderer
checks where an adapter is available. `cargo test -p lace-widgets` tests the
custom widget layer. GUI tests and examples need the platform window
libraries and, on Windows, the workspace's 8 MB stack flag.

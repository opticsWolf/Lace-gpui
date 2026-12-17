# Code smell report — Lace-gpui

**Date:** 2026-12-16
**Tool:** `coderadar-rs` 0.16.0 (spec v3.6), run from the repo-local `.venv`
**Scope:** `src/`, `lace-widgets/src/`, `lace-widgets/examples/`, `examples/`, `tests/` — Rust source only
**Out of scope:** `patches/` (vendored `gpui-fast-windows`, excluded from the Cargo workspace), `target/`, `.venv/`, `.coderadar/`

This is a pick-up-later list. The short version: one rule (`dead-code`) is pure noise and
should be ignored; the complexity/layout rules produced a short, concrete refactor list.

---

## TL;DR

| | Count |
|---|---:|
| Raw findings (`get-smells`, normal strictness) | 573 |
| `dead-code` findings — **all false positives** (see below) | 325 |
| Usable findings (complexity / size / layout) | **248** |
| … in shipped code (`src/`, `lace-widgets/src/`, `tests/`) | 191 |
| … in demo code (`examples/`, `lace-widgets/examples/`) | 57 |

Five files carry most of the real complexity:

1. `src/theme_json.rs` — `spec_from_lace`, cyclomatic **74**, ~185 lines
2. `src/sidebar.rs` — `Sidebars`, the only **god class**: 2,512 lines, ~94 functions, WMC 192
3. `src/edge_tabs.rs` — `EdgeTabBar.render`, **487 lines** in one function (largest in the repo)
4. `src/engine.rs` — `build_unenforced`, 288 lines, cyclomatic 34
5. `src/contrast.rs` — `Ref` (`set` cc 35, `get` cc 27, `enforce` cc 22, WMC 77)

Plus a second tier inside `lace-widgets`: `Scrollbar.render`, `Slider.render`, `ItemView`
(the worst widget: WMC 206), `Splitter.render`, `Menu.panel`, `Dial.render`, `SpinBox.render_face`.

Structured extraction (per-file / per-widget helpers) is the right fix for the size findings;
the high-cyclomatic ones want a table or a small state machine rather than more branches.

---

## How to reproduce

```bash
# one-shot index (store lives in .coderadar/, config in .coderadar.toml — both gitignored)
.venv/Scripts/coderadar.exe reindex --full

# full list, machine-readable
.venv/Scripts/coderadar.exe get-smells --format json > /tmp/smells.json

# single rule
.venv/Scripts/coderadar.exe get-smells --rule-id long-method

# duplication
.venv/Scripts/coderadar.exe find-clones --min-lines 25 --min-similarity 0.85
```

`patches/**` was added to `[project] exclude` in `.coderadar.toml` before this report was
generated. Without it, `patches/` contributes 597 of 1,170 raw findings (51%) and halves the
usefulness of every command. If the store is rebuilt elsewhere, re-add that exclude.

Index numbers, before → after excluding `patches/**`:

| Metric | With `patches/` | Without |
|---|---:|---:|
| Files | 99 | 58 |
| Modules | 99 | 58 |
| Classes | 365 | 266 |
| Functions | 2,351 | 1,509 |
| Call edges | 4,805 | 2,776 |

Note: don't run two `coderadar` commands against the same store at once — the second one fails
with `database is locked` and silently falls back to a full re-analyze.

---

## Rule reliability — read before acting on anything

### `dead-code`: do not use on this codebase

325 findings in 573, and **none of them are real**:

| Check | Count |
|---|---:|
| `dead-code` findings in our code | 325 |
| Have a call/reference site elsewhere in our crates | 320 |
| No reference found anywhere — checked by hand | 5 |
| …of those, methods overriding a trait (dispatch is invisible to the graph) | 5 |

The five "no reference" candidates are all trait impls, which are called through `dyn`/generics:

- `src/geometry.rs` `GeometryDockSkin.build_placeholder`, `.render_drop_indicator`,
  `.closed_dock_extent` — bodies inside `impl DockAreaRenderer for GeometryDockSkin`
  (`DockAreaRenderer` is `gpui_kit::base::dock::DockAreaRenderer`)
- `lace-widgets/src/controls/menu.rs` `Fan.source_location`
- `lace-widgets/src/style/mod.rs` `FontScaled.source_location` — gpui `Element::source_location`

Why the 320 are false: the graph does not resolve calls through struct fields or trait
dispatch. Verified examples:

| Reported unreachable | Where it is called |
|---|---|
| `src/edge_tabs.rs` `EdgeTabBar.render` ("487 lines") | `src/geometry.rs:1439` — `self.strip.render(...)` |
| `src/geometry.rs` `GeometryDockSkin.render_dock` | `src/geometry.rs:876` — `self.inner.render_dock(...)` |
| `src/edge_tabs.rs` `EdgeTabBar.toolbar` | `src/edge_tabs.rs:969` — `self.toolbar(...)` |

40 of the false positives are named `render`, 31 `new`, 10 `drop`; the rest are `render_face`,
`panel`, `toolbar`, `render_dock`, `frame`, etc. — all widget/`Render` plumbing.

**Rule of thumb: never delete code because CodeRadar says `dead-code`; grep first.**

### Rules that came back clean

| Rule | Findings | Meaning |
|---|---:|---|
| `find-clones` (≥25 lines, ≥85% similarity) | 0 in our code (3 groups, all in `patches/`) | no meaningful duplication |
| `too-many-fields` | 0 | |
| `data-class` | 0 | |
| `dead-branch` | 0 | |
| `intra-dead-statements` | 0 | |

---

## Priority targets — shipped code

### P1 · `src/theme_json.rs` — `spec_from_lace` (cyclomatic 74, ~185 LOC)

Lines 154–339 of a 784-line file. A hand-rolled theme-JSON reader: `EXTENDS_KEYS` probing,
per-field parsing, error construction (`ThemeJsonError::Value`), and the name-leak rule all in one
function, with nesting depth 5. It is three to four times over the critical threshold and the
single worst function in the repo.

Suggestion: table-driven per-field parser (`field -> opt/required extractor`), keep error
construction in one helper, isolate the `extends` seed lookup. The sibling `spec_json`
(cyclomatic 17) is fine but shares the error-helper shape, so extract that first.

### P1 · `src/sidebar.rs` — `Sidebars` (god class: WMC 192, 2,512 lines, ~94 fns)

The only `god-class` finding, and it is also flagged as a brain-method owner. `Sidebars` is split
across `impl` blocks at lines 550, 1932 (`impl Render for Sidebars`) and 2102, and the file holds
five other public types (`SidebarOrigin`, `SidebarEntry`, `SidebarsState`, `PinnedEntry`,
`RestoreReport`, `SidebarStyle`) plus private drag/slide state.

- `Sidebars.overlay` — 215 LOC, cyclomatic 24 (Critical)
- `Sidebars.render` — cyclomatic 12 (High), `dock_edge` cc 10
- 24 usable findings in the file — the most of any file in the repo

Suggestion: split by concern — state (`SidebarsState` and friends) vs. interaction (`overlay`,
drag, hit-test) vs. rendering. `overlay` and `render` are the first two to break up.

### P1 · `src/edge_tabs.rs` — `EdgeTabBar.render` (487 LOC, cyclomatic 17)

Largest function in the repo by a wide margin (~3x the next one). `dock_toggle` (cc 16) is in
the same file; 9 findings total. The `impl` holds `render`, `toolbar`, `dock_toggle`, `frame`
and style helpers; the render body is doing layout, state evaluation and drawing at once.

Suggestion: extract per-portion helpers (left/right chrome, focus ring, per-button rendering)
before touching `dock_toggle`.

### P1 · `src/engine.rs` — `build_unenforced` (288 LOC, cyclomatic 34)

The theme build pipeline entry point: 34 branches and close to 300 lines. Suggestion: split by
pipeline stage; the name (`unenforced`) suggests it already separates an enforcement variant
(`enforce`, cc 22, in `src/contrast.rs`).

### P2 · `src/contrast.rs` — `Ref` (WMC 77)

An 816-line file where most of the weight sits in `impl Ref` (line 143):

| Method | Signal |
|---|---|
| `Ref.set` | cyclomatic 35 (Critical) |
| `Ref.get` | cyclomatic 27 (Critical) |
| `enforce` | cyclomatic 22 (Critical), nesting depth 5 |
| `Ref.is_explicit` | cyclomatic 15 (High) |

Suggestion: `set`/`get` look like big match ladders over role keys — a table or per-role
descriptor removes most branches. Do this after `spec_from_lace` since the two meet at theme
override handling.

### P2 · `lace-widgets` — the heavy widgets

| Widget | Where | Signal |
|---|---|---|
| `ItemView` | `src/views/view.rs` | WMC **206** (worst class in the crate), `render_cell` 317 LOC / cc 33 / **8 params**, `render` 193 LOC / cc 14, `on_key` cc 23 depth 6, `layout_columns` cc 11; 19 findings in the file |
| `Scrollbar` | `src/controls/chrome.rs` | `render` 176 LOC / cc **43**, WMC 50, nesting depth 8 |
| `Slider` | `src/controls/range.rs` | `render` 193 LOC / cc **38**, WMC 48; `Dial.render` cc 23; 14 findings in the file |
| `Splitter` | `src/controls/chrome.rs` | `render` 131 LOC / cc 20, WMC 27 |
| `Menu` | `src/controls/menu.rs` | `panel` cc 22, 6 params, WMC 38; `Fan.paint` 7 params |
| `SpinBox` | `src/controls/field.rs` | `render_face` cc 18, depth 6, WMC 37 |
| `PushButton` | `src/controls/button.rs` | `render_face` cc 16, WMC 36 |
| `Button` styling | `src/style/rules.rs` | `button_face` nesting depth **9** — deepest in our code; `scrollbar` depth 6 |

These are immediate-mode paint functions: most of the branch count is widget-state switches
(hovered/pressed/disabled/focused). A small state enum computed once before painting usually
collapses `render`/`render_face` from dozens of branches to a handful.

### P3 · Smaller items worth sweeping when nearby

- **Long parameter lists (39 shipped):** `ItemView.render_cell` (8), `FontScaled.paint` (7),
  `glyph::paint_arc` (7), `Fan.paint` (7), `src/restore.rs::put_back` (7), `Menu.panel` (6),
  `src/geometry.rs::animated_bar` (6), `FloatingLayer.place` (6), `edge_bands::seam` (6).
  The four `paint*` helpers would read better with a small `Paint`/`Style` struct.
- **Long methods (60 shipped):** besides the P1/P2 entries — `src/base_style.rs::BaseStyle.apply`
  (221 LOC), `src/skin.rs::apply_to_theme_color` (212 LOC), `src/geometry.rs::GeometryDockSkin`
  (`render_dock` cc 22; WMC 72 total for the type), `src/dock_icons.rs::DockIcon.stem/.svg` (cc 14
  each), `src/overrides.rs::hold` (cc 12).
- **Nesting (41 shipped):** after `button_face` (9), `Scrollbar.render` (8), `SpinBox.render_face`
  (6), `ItemView.on_key` (6), `Rating.render` (6), `theme_json::spec_from_lace` (5),
  `contrast::enforce` (5), `ItemView.click_row` (5).
- **`excessive-returns`: 1 shipped finding** (see Appendix A).

### P4 · Demo code (`examples/`, `lace-widgets/examples/`)

57 findings, 41 of them in `examples/lace_workbench.rs`, `examples/widgets.rs`,
`examples/dock_geometry.rs`, `examples/gallery.rs` and `lace-widgets/examples/lacestyle.rs`.
These are long page-builder functions by design (`WidgetsApp.controls_page` 381 LOC cc 1,
`data_page` 323, `feedback_page` 273, `forms_page` 240, `navigation_page` 201;
`Workbench.new` 292) — low cyclomatic, mostly sequential element construction.
`Gallery.cell` (cc 47) is the one genuinely branch-heavy demo function; `Gallery.tree` depth 6.
**Low priority**; leave alone unless a demo is being rewritten anyway.

---

## Suggested order of work

1. `theme_json.rs::spec_from_lace` (+ `spec_json` helper extraction) — worst cc, self-contained
2. `lace-widgets` paint functions — `Scrollbar.render`, `Slider.render`, `ItemView.render_cell`
   (state enum computed before painting)
3. `Sidebars` split (`overlay`, `render`, drag state) — biggest structural win
4. `EdgeTabBar.render` — largest single body
5. `contrast::Ref` (`set`/`get`/`enforce`) — table-driven role handling
6. Long-parameter sweep + nesting cleanup (opportunistic, only when touching those functions)

Nothing here is a bug; all of it is readability/change-risk. The crate has zero duplication and
zero field-bag/data-class smells, so scope is well controlled.

---

## Caveats on the metrics

- **Cyclomatic count** is tree-sitter's path count. Rust `match`/`if let`/`?`/`&&` each add a
  path; paint functions over enum state will read high even when written cleanly. Use the rank,
  not the absolute number.
- **LOC** counts lines between the entity's start and end; multi-line element trees inflate it.
- **WMC** sums method cyclomatic per class — `Sidebars`, `ItemView` and `ItemView`-adjacent widgets
  dominate mostly because they have many methods, not just deep ones.
- The graph is **file-level**; `#[cfg(test)]` modules are included in the same file but separate
  entities, so tests did not pollute the production functions.
- **False negatives:** trait impls (`Render::render`, `Element::*`, `Drop::drop`) and calls
  through fields are invisible to the call graph, which is why `dead-code` is unusable and why
  the graph under-reports reachability. Complexity rules don't depend on edges, so they're fine.

---

## Appendix A — shipped code (src/, lace-widgets/src/, tests/)

### high-cyclomatic-complexity — 37 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `src/theme_json.rs` `spec_from_lace` | Critical | cyclomatic 74 |
| `lace-widgets/src/controls/chrome.rs` `Scrollbar.render` | Critical | cyclomatic 43 |
| `lace-widgets/src/controls/range.rs` `Slider.render` | Critical | cyclomatic 38 |
| `src/contrast.rs` `Ref.set` | Critical | cyclomatic 35 |
| `src/engine.rs` `build_unenforced` | Critical | cyclomatic 34 |
| `lace-widgets/src/views/view.rs` `ItemView.render_cell` | Critical | cyclomatic 33 |
| `src/contrast.rs` `Ref.get` | Critical | cyclomatic 27 |
| `src/sidebar.rs` `Sidebars.overlay` | Critical | cyclomatic 24 |
| `lace-widgets/src/controls/range.rs` `Dial.render` | Critical | cyclomatic 23 |
| `lace-widgets/src/views/view.rs` `ItemView.on_key` | Critical | cyclomatic 23 |
| `lace-widgets/src/controls/menu.rs` `Menu.panel` | Critical | cyclomatic 22 |
| `src/geometry.rs` `GeometryDockSkin.render_dock` | Critical | cyclomatic 22 |
| `src/contrast.rs` `enforce` | Critical | cyclomatic 22 |
| `lace-widgets/src/controls/chrome.rs` `Splitter.render` | Critical | cyclomatic 20 |
| `lace-widgets/src/controls/field.rs` `SpinBox.render_face` | High | cyclomatic 18 |
| `src/theme_json.rs` `spec_json` | High | cyclomatic 17 |
| `src/edge_tabs.rs` `EdgeTabBar.render` | High | cyclomatic 17 |
| `src/edge_tabs.rs` `EdgeTabBar.dock_toggle` | High | cyclomatic 16 |
| `lace-widgets/src/controls/button.rs` `PushButton.render_face` | High | cyclomatic 16 |
| `src/contrast.rs` `Ref.is_explicit` | High | cyclomatic 15 |
| `lace-widgets/src/controls/container.rs` `tab_div` | High | cyclomatic 14 |
| `src/dock_icons.rs` `DockIcon.stem` | High | cyclomatic 14 |
| `src/dock_icons.rs` `DockIcon.svg` | High | cyclomatic 14 |
| `lace-widgets/src/views/view.rs` `ItemView.render` | High | cyclomatic 14 |
| `src/overrides.rs` `hold` | High | cyclomatic 12 |
| `src/sidebar.rs` `Sidebars.render` | High | cyclomatic 12 |
| `src/geometry.rs` `splitter_bar` | High | cyclomatic 12 |
| `lace-widgets/src/controls/range.rs` `ProgressBar.render` | High | cyclomatic 11 |
| `src/geometry.rs` `GeometryTabGroup.render_tab_bar` | High | cyclomatic 11 |
| `src/geometry.rs` `GeometryDockSkin.frame` | High | cyclomatic 11 |
| `lace-widgets/src/controls/container.rs` `MenuItem.render` | High | cyclomatic 11 |
| `lace-widgets/src/views/view.rs` `ItemView.layout_columns` | High | cyclomatic 11 |
| `lace-widgets/src/controls/field.rs` `ComboBox.render_face` | High | cyclomatic 10 |
| `src/sidebar.rs` `Sidebars.dock_edge` | High | cyclomatic 10 |
| `src/theme_json.rs` `spec_from_kit` | High | cyclomatic 10 |
| `src/sidebar.rs` `Sidebars.on_dock_event` | High | cyclomatic 10 |
| `src/geometry.rs` `GeometryDockSkin.render_split_handle` | High | cyclomatic 10 |

### brain-method — 12 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `lace-widgets/src/views/view.rs` `ItemView` | Critical | WMC 206, max cc 33 |
| `src/contrast.rs` `Ref` | Critical | WMC 77, max cc 35 |
| `lace-widgets/src/controls/chrome.rs` `Scrollbar` | Critical | WMC 50, max cc 43 |
| `lace-widgets/src/controls/range.rs` `Slider` | Critical | WMC 48, max cc 38 |
| `src/sidebar.rs` `Sidebars` | High | WMC 192, max cc 24 |
| `src/geometry.rs` `GeometryDockSkin` | High | WMC 72, max cc 22 |
| `lace-widgets/src/controls/menu.rs` `Menu` | High | WMC 38, max cc 22 |
| `lace-widgets/src/controls/field.rs` `SpinBox` | High | WMC 37, max cc 18 |
| `lace-widgets/src/controls/button.rs` `PushButton` | High | WMC 36, max cc 16 |
| `src/edge_tabs.rs` `EdgeTabBar` | High | WMC 36, max cc 17 |
| `lace-widgets/src/controls/range.rs` `Dial` | High | WMC 30, max cc 23 |
| `lace-widgets/src/controls/chrome.rs` `Splitter` | High | WMC 27, max cc 20 |

### god-class — 1 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `src/sidebar.rs` `Sidebars` | Critical | WMC 192, CBO 5 |

### long-method — 60 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `src/edge_tabs.rs` `EdgeTabBar.render` | High | LOC 487, cyclomatic 17 |
| `lace-widgets/src/views/view.rs` `ItemView.render_cell` | High | LOC 317, cyclomatic 33 |
| `src/engine.rs` `build_unenforced` | High | LOC 288, cyclomatic 34 |
| `src/base_style.rs` `BaseStyle.apply` | High | LOC 221, cyclomatic 4 |
| `src/sidebar.rs` `Sidebars.overlay` | High | LOC 215, cyclomatic 24 |
| `src/skin.rs` `apply_to_theme_color` | High | LOC 212, cyclomatic 3 |
| `lace-widgets/src/controls/range.rs` `Slider.render` | High | LOC 193, cyclomatic 38 |
| `lace-widgets/src/views/view.rs` `ItemView.render` | High | LOC 193, cyclomatic 14 |
| `src/theme_json.rs` `spec_from_lace` | High | LOC 186, cyclomatic 74 |
| `src/contrast.rs` `enforce` | High | LOC 183, cyclomatic 22 |
| `lace-widgets/src/controls/field.rs` `ComboBox.render_face` | High | LOC 179, cyclomatic 10 |
| `lace-widgets/src/controls/chrome.rs` `Scrollbar.render` | High | LOC 176, cyclomatic 43 |
| `lace-widgets/src/controls/field.rs` `SpinBox.render_face` | High | LOC 149, cyclomatic 18 |
| `src/sidebar.rs` `Sidebars.render` | High | LOC 143, cyclomatic 12 |
| `src/contrast.rs` `Ref.set` | High | LOC 140, cyclomatic 35 |
| `src/geometry.rs` `GeometryDockSkin.render_dock` | High | LOC 131, cyclomatic 22 |
| `lace-widgets/src/controls/chrome.rs` `Splitter.render` | High | LOC 131, cyclomatic 20 |
| `lace-widgets/src/controls/range.rs` `Dial.render` | High | LOC 130, cyclomatic 23 |
| `lace-widgets/src/controls/menu.rs` `Menu.panel` | High | LOC 118, cyclomatic 22 |
| `src/geometry.rs` `GeometryTabGroup.frame` | High | LOC 117, cyclomatic 8 |
| `src/sidebar.rs` `Sidebars.tab` | High | LOC 112, cyclomatic 6 |
| `lace-widgets/src/views/view.rs` `ItemView.on_key` | High | LOC 57, cyclomatic 23 |
| `src/contrast.rs` `Ref.get` | High | LOC 30, cyclomatic 27 |
| `src/edge_tabs.rs` `EdgeTabBar.toolbar` | Medium | LOC 97, cyclomatic 3 |
| `src/theme_json.rs` `spec_json` | Medium | LOC 96, cyclomatic 17 |
| `src/floating.rs` `FloatingPane.render` | Medium | LOC 96, cyclomatic 5 |
| `src/sidebar.rs` `Sidebars.missing_overlay` | Medium | LOC 90, cyclomatic 5 |
| `src/geometry.rs` `GeometryTabGroup.render_tab_bar` | Medium | LOC 89, cyclomatic 11 |
| `lace-widgets/src/controls/toggle.rs` `Switch.render` | Medium | LOC 89, cyclomatic 9 |
| `lace-widgets/src/controls/button.rs` `PushButton.render_face` | Medium | LOC 88, cyclomatic 16 |
| `src/floating.rs` `FloatingLayer.render` | Medium | LOC 87, cyclomatic 2 |
| `src/sidebar.rs` `Sidebars.missing_tab` | Medium | LOC 86, cyclomatic 4 |
| `lace-widgets/src/controls/button.rs` `ToolButton.render` | Medium | LOC 78, cyclomatic 8 |
| `lace-widgets/src/views/view.rs` `ItemView.render_rows` | Medium | LOC 78, cyclomatic 8 |
| `src/floating.rs` `FloatingLayer.missing_card` | Medium | LOC 73, cyclomatic 1 |
| `lace-widgets/src/controls/container.rs` `CollapsibleGroupBox.render` | Medium | LOC 72, cyclomatic 6 |
| `lace-widgets/src/controls/nav.rs` `Stepper.render` | Medium | LOC 70, cyclomatic 8 |
| `lace-widgets/src/views/view.rs` `ItemView.render_header` | Medium | LOC 68, cyclomatic 4 |
| `src/overrides.rs` `hold` | Medium | LOC 66, cyclomatic 12 |
| `lace-widgets/src/controls/container.rs` `MenuItem.render` | Medium | LOC 65, cyclomatic 11 |
| `lace-widgets/src/controls/button.rs` `ButtonRow.render` | Medium | LOC 64, cyclomatic 7 |
| `tests/classic_parity.rs` `classic_themes_match_lace_shared_tokens` | Medium | LOC 62, cyclomatic 2 |
| `src/base_style.rs` `BaseStyle.derive` | Medium | LOC 60, cyclomatic 1 |
| `lace-widgets/src/controls/toggle.rs` `Segmented.render` | Medium | LOC 58, cyclomatic 5 |
| `src/theme_json.rs` `spec_from_kit` | Medium | LOC 58, cyclomatic 10 |
| `src/sidebar.rs` `Sidebars.rail` | Medium | LOC 58, cyclomatic 9 |
| `lace-widgets/src/controls/range.rs` `DynamicSlider.render` | Medium | LOC 56, cyclomatic 4 |
| `src/geometry.rs` `GeometryDockSkin.render_split_handle` | Medium | LOC 55, cyclomatic 10 |
| `src/edge_tabs.rs` `EdgeTabBar.dock_toggle` | Medium | LOC 53, cyclomatic 16 |
| `src/sidebar.rs` `Sidebars.restore` | Medium | LOC 53, cyclomatic 6 |
| `lace-widgets/src/controls/range.rs` `ProgressBar.render` | Medium | LOC 47, cyclomatic 11 |
| `src/geometry.rs` `splitter_bar` | Medium | LOC 44, cyclomatic 12 |
| `lace-widgets/src/views/view.rs` `ItemView.layout_columns` | Medium | LOC 40, cyclomatic 11 |
| `src/sidebar.rs` `Sidebars.dock_edge` | Medium | LOC 39, cyclomatic 10 |
| `src/sidebar.rs` `Sidebars.on_dock_event` | Medium | LOC 36, cyclomatic 10 |
| `lace-widgets/src/controls/container.rs` `tab_div` | Medium | LOC 34, cyclomatic 14 |
| `src/geometry.rs` `GeometryDockSkin.frame` | Medium | LOC 32, cyclomatic 11 |
| `src/contrast.rs` `Ref.is_explicit` | Medium | LOC 18, cyclomatic 15 |
| `src/dock_icons.rs` `DockIcon.stem` | Medium | LOC 17, cyclomatic 14 |
| `src/dock_icons.rs` `DockIcon.svg` | Medium | LOC 17, cyclomatic 14 |

### deep-nesting — 41 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `lace-widgets/src/style/rules.rs` `button_face` | High | depth 9 |
| `lace-widgets/src/controls/chrome.rs` `Scrollbar.render` | High | depth 8 |
| `lace-widgets/src/controls/field.rs` `SpinBox.render_face` | High | depth 6 |
| `lace-widgets/src/views/view.rs` `ItemView.on_key` | High | depth 6 |
| `lace-widgets/src/controls/toggle.rs` `Rating.render` | High | depth 6 |
| `lace-widgets/src/style/rules.rs` `scrollbar` | High | depth 6 |
| `lace-widgets/src/views/view.rs` `ItemView.click_row` | Medium | depth 5 |
| `src/theme_json.rs` `spec_from_lace` | Medium | depth 5 |
| `src/contrast.rs` `enforce` | Medium | depth 5 |
| `lace-widgets/src/controls/nav.rs` `Breadcrumb.render` | Medium | depth 5 |
| `src/sidebar.rs` `Sidebars.on_dock_event` | Medium | depth 5 |
| `lace-widgets/src/controls/range.rs` `Slider.render` | Medium | depth 5 |
| `src/floating.rs` `FloatingLayer.restore` | Medium | depth 5 |
| `lace-widgets/src/controls/menu.rs` `Menu.panel` | Medium | depth 4 |
| `lace-widgets/src/controls/range.rs` `ProgressBar.render` | Medium | depth 4 |
| `src/overrides.rs` `ThemeOverrides.from_map` | Medium | depth 4 |
| `src/contrast.rs` `status_pass` | Medium | depth 4 |
| `src/geometry.rs` `GeometryDockSkin.render_dock` | Medium | depth 4 |
| `lace-widgets/src/style/rules.rs` `scroll_step` | Medium | depth 4 |
| `lace-widgets/src/style/rules.rs` `check_box` | Medium | depth 4 |
| `lace-widgets/src/controls/chrome.rs` `Splitter.render` | Medium | depth 4 |
| `lace-widgets/src/views/model.rs` `ItemModel.refresh_tristate` | Medium | depth 4 |
| `src/sidebar.rs` `Sidebars.load_bands` | Medium | depth 4 |
| `src/contrast.rs` `Ref.set` | Medium | depth 4 |
| `lace-widgets/src/controls/nav.rs` `page_slots` | Medium | depth 4 |
| `lace-widgets/src/style/rules.rs` `tab` | Medium | depth 4 |
| `src/overrides.rs` `hold` | Medium | depth 4 |
| `src/color.rs` `ensure_contrast` | Medium | depth 4 |
| `lace-widgets/src/style/rules.rs` `tab_close` | Medium | depth 4 |
| `lace-widgets/src/controls/toggle.rs` `Switch.render` | Medium | depth 4 |
| `lace-widgets/src/views/view.rs` `ItemView.render_cell` | Medium | depth 4 |
| `lace-widgets/src/controls/range.rs` `Dial.render` | Medium | depth 4 |
| `src/sidebar.rs` `nearest_edge` | Medium | depth 4 |
| `lace-widgets/src/style/rules.rs` `item_row` | Medium | depth 4 |
| `lace-widgets/src/views/view.rs` `ItemView.render_rows` | Medium | depth 4 |
| `lace-widgets/src/style/rules.rs` `field` | Medium | depth 4 |
| `src/sidebar.rs` `SidebarStyle.outline_for` | Medium | depth 4 |
| `lace-widgets/src/style/tones.rs` `star` | Medium | depth 4 |
| `src/base_style.rs` `accent_gradients_never_weaken_their_foreground` | Medium | depth 4 |
| `lace-widgets/src/controls/button.rs` `apply_face` | Medium | depth 4 |
| `lace-widgets/src/style/tones.rs` `switch` | Medium | depth 4 |

### long-parameter-list — 39 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `lace-widgets/src/views/view.rs` `ItemView.render_cell` | High | 8 params |
| `lace-widgets/src/style/mod.rs` `FontScaled.paint` | High | 7 params |
| `lace-widgets/src/glyph.rs` `paint_arc` | High | 7 params |
| `lace-widgets/src/controls/menu.rs` `Fan.paint` | High | 7 params |
| `src/restore.rs` `put_back` | High | 7 params |
| `lace-widgets/src/controls/menu.rs` `Menu.panel` | Medium | 6 params |
| `src/geometry.rs` `animated_bar` | Medium | 6 params |
| `src/floating.rs` `FloatingLayer.place` | Medium | 6 params |
| `src/edge_bands.rs` `seam` | Medium | 6 params |
| `src/sidebar.rs` `Sidebars.move_docked` | Medium | 6 params |
| `lace-widgets/src/controls/menu.rs` `Fan.prepaint` | Medium | 6 params |
| `lace-widgets/src/controls/chrome.rs` `restacked_across` | Medium | 6 params |
| `lace-widgets/src/style/mod.rs` `FontScaled.prepaint` | Medium | 6 params |
| `src/engine.rs` `spec_from_hex` | Medium | 6 params |
| `lace-widgets/src/controls/range.rs` `round_rect` | Info | 5 params |
| `src/sidebar.rs` `vertical_label` | Info | 5 params |
| `lace-widgets/src/glyph.rs` `paint_line` | Info | 5 params |
| `src/skin.rs` `publish` | Info | 5 params |
| `lace-widgets/src/controls/range.rs` `paint_knob` | Info | 5 params |
| `src/floating.rs` `FloatingLayer.float_view` | Info | 5 params |
| `src/overrides.rs` `hold` | Info | 5 params |
| `lace-widgets/src/views/view.rs` `ItemView.click_row` | Info | 5 params |
| `src/sidebar.rs` `Sidebars.rail` | Info | 5 params |
| `src/geometry.rs` `GeometryDockSkin.dock_area` | Info | 5 params |
| `src/edge_tabs.rs` `EdgeTabBar.toolbar` | Info | 5 params |
| `lace-widgets/src/glyph.rs` `paint_chevron` | Info | 5 params |
| `src/floating.rs` `FloatingLayer.float` | Info | 5 params |
| `lace-widgets/src/views/view.rs` `ColumnLayout.groups` | Info | 5 params |
| `src/edge_tabs.rs` `EdgeTabBar.render` | Info | 5 params |
| `lace-widgets/src/controls/button.rs` `refold` | Info | 5 params |
| `lace-widgets/src/glyph.rs` `paint_triangle` | Info | 5 params |
| `lace-widgets/src/style/paint.rs` `legible` | Info | 5 params |
| `src/edge_tabs.rs` `TabOverflow.from_excess` | Info | 5 params |
| `lace-widgets/src/style/mod.rs` `FontScaled.under` | Info | 5 params |
| `src/geometry.rs` `splitter_bar` | Info | 5 params |
| `src/sidebar.rs` `Sidebars.dock_pinned_at` | Info | 5 params |
| `src/sidebar.rs` `Sidebars.missing_tab` | Info | 5 params |
| `lace-widgets/src/views/view.rs` `ItemView.accessible_cell_label` | Info | 5 params |
| `src/base_style.rs` `BaseStyle.derive` | Info | 5 params |

### excessive-returns — 1 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `src/theme_json.rs` `spec_from_lace` | High | returns 12.0 |

## Appendix B — demo code (examples/, lace-widgets/examples/)

### high-cyclomatic-complexity — 7 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `lace-widgets/examples/lacestyle.rs` `Gallery.cell` | Critical | cyclomatic 47 |
| `examples/lace_workbench.rs` `rebuild` | High | cyclomatic 15 |
| `examples/lace_workbench.rs` `key_icon` | High | cyclomatic 15 |
| `examples/dock_geometry.rs` `panel_icon` | High | cyclomatic 13 |
| `lace-widgets/examples/lacestyle.rs` `Gallery.tree` | High | cyclomatic 12 |
| `examples/dump_tokens.rs` `main` | High | cyclomatic 10 |
| `examples/lace_workbench.rs` `Workbench.new` | High | cyclomatic 10 |

### brain-method — 1 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `lace-widgets/examples/lacestyle.rs` `Gallery` | Critical | WMC 81, max cc 47 |

### long-method — 41 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `examples/widgets.rs` `WidgetsApp.controls_page` | High | LOC 381, cyclomatic 1 |
| `examples/widgets.rs` `WidgetsApp.data_page` | High | LOC 323, cyclomatic 2 |
| `examples/lace_workbench.rs` `Workbench.new` | High | LOC 292, cyclomatic 10 |
| `examples/widgets.rs` `WidgetsApp.feedback_page` | High | LOC 273, cyclomatic 1 |
| `examples/widgets.rs` `WidgetsApp.forms_page` | High | LOC 240, cyclomatic 1 |
| `examples/widgets.rs` `WidgetsApp.navigation_page` | High | LOC 201, cyclomatic 1 |
| `lace-widgets/examples/lacestyle_parts/kit.rs` `Kit.stock_cards` | High | LOC 200, cyclomatic 3 |
| `examples/dump_tokens.rs` `main` | High | LOC 191, cyclomatic 10 |
| `lace-widgets/examples/lacestyle.rs` `Gallery.widgets` | High | LOC 187, cyclomatic 4 |
| `examples/widgets.rs` `WidgetsApp.header` | High | LOC 180, cyclomatic 4 |
| `lace-widgets/examples/lacestyle_parts/kit.rs` `Kit.lace_cards` | High | LOC 171, cyclomatic 1 |
| `examples/lace_workbench.rs` `Controls.render` | High | LOC 168, cyclomatic 1 |
| `examples/gallery.rs` `GeoPanel.render` | High | LOC 168, cyclomatic 2 |
| `examples/dock_geometry.rs` `DockGeometryDemo.new` | High | LOC 163, cyclomatic 4 |
| `examples/lace_workbench.rs` `Workbench.render` | High | LOC 123, cyclomatic 1 |
| `examples/widgets.rs` `WidgetsApp.sidebar` | High | LOC 122, cyclomatic 1 |
| `lace-widgets/examples/lacestyle.rs` `Gallery.tree` | High | LOC 118, cyclomatic 12 |
| `examples/dock_geometry.rs` `DockGeometryDemo.render` | High | LOC 111, cyclomatic 3 |
| `examples/buttons.rs` `ButtonsApp.render` | High | LOC 110, cyclomatic 2 |
| `lace-widgets/examples/lacestyle.rs` `Gallery.cell` | High | LOC 100, cyclomatic 47 |
| `examples/lace_workbench.rs` `Workbench.load_layout` | Medium | LOC 91, cyclomatic 9 |
| `examples/lace_workbench.rs` `workbench_band_drags` | Medium | LOC 87, cyclomatic 3 |
| `examples/widgets.rs` `WidgetsApp.new` | Medium | LOC 79, cyclomatic 1 |
| `examples/lace_workbench.rs` `Properties.render` | Medium | LOC 76, cyclomatic 1 |
| `examples/buttons.rs` `toggle_row` | Medium | LOC 73, cyclomatic 1 |
| `examples/lace_workbench.rs` `Appearance.render` | Medium | LOC 64, cyclomatic 1 |
| `examples/gallery.rs` `Gallery.new` | Medium | LOC 64, cyclomatic 1 |
| `examples/buttons.rs` `group_row` | Medium | LOC 62, cyclomatic 3 |
| `lace-widgets/examples/lacestyle.rs` `Gallery.table` | Medium | LOC 62, cyclomatic 1 |
| `examples/widgets.rs` `WidgetsApp.content_header` | Medium | LOC 61, cyclomatic 1 |
| `lace-widgets/examples/lacestyle.rs` `Gallery.views` | Medium | LOC 60, cyclomatic 1 |
| `lace-widgets/examples/lazy_table.rs` `Demo.new` | Medium | LOC 56, cyclomatic 5 |
| `lace-widgets/examples/lacestyle.rs` `Gallery.render` | Medium | LOC 55, cyclomatic 6 |
| `lace-widgets/examples/lacestyle.rs` `Gallery.splitters` | Medium | LOC 54, cyclomatic 1 |
| `examples/lace_workbench.rs` `Workbench.load_theme_json` | Medium | LOC 52, cyclomatic 5 |
| `lace-widgets/examples/lacestyle_parts/kit.rs` `Kit.new` | Medium | LOC 50, cyclomatic 2 |
| `examples/lace_workbench.rs` `Editor.render` | Medium | LOC 50, cyclomatic 1 |
| `examples/lace_workbench.rs` `Layout.render` | Medium | LOC 50, cyclomatic 1 |
| `examples/lace_workbench.rs` `rebuild` | Medium | LOC 27, cyclomatic 15 |
| `examples/lace_workbench.rs` `key_icon` | Medium | LOC 18, cyclomatic 15 |
| `examples/dock_geometry.rs` `panel_icon` | Medium | LOC 16, cyclomatic 13 |

### deep-nesting — 3 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `lace-widgets/examples/lacestyle.rs` `Gallery.tree` | High | depth 6 |
| `examples/lace_workbench.rs` `Explorer.new` | Medium | depth 4 |
| `lace-widgets/examples/lacestyle.rs` `tree_view` | Medium | depth 4 |

### long-parameter-list — 4 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `examples/gallery.rs` `swatch` | High | 7 params |
| `examples/widgets.rs` `glow_switch` | Medium | 6 params |
| `examples/gallery.rs` `chip` | Medium | 6 params |
| `examples/gallery.rs` `border_box` | Info | 5 params |

### excessive-returns — 1 finding(s)

| Entity | Severity | Signal |
|---|---|---|
| `examples/lace_workbench.rs` `workbench_band_drags` | Medium | returns 6.0 |


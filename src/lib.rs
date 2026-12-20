//! lace-gpui — Lace's OKLCH theming engine, ported to gpui-kit.
//!
//! Lace ([opticsWolf/Lace](https://github.com/opticsWolf/Lace), Apache-2.0)
//! derives a complete dock theme from three to five seed colours in OKLCH,
//! then lifts every token that still misses a WCAG contrast or surface
//! separation floor. This crate ports that engine to Rust for
//! [gpui-kit](https://crates.io/crates/gpui-kit) (formerly gpui-component):
//!
//! - [`color`] — the zero-dependency colour core (OKLab/OKLCH, WCAG, gamut
//!   mapping). No gpui, no Qt, no serde: build it anywhere.
//! - [`engine`] — [`ThemeSpec`](engine::ThemeSpec) → [`Tokens`](engine::Tokens)
//!   derivation (Lace's `_DEPTH` steps, selection modes, keep_tint).
//! - [`contrast`] — the rulebook: WCAG floors per role and contrast level,
//!   surface separation per depth, explicit-colour capping, and [`enforce`].
//! - [`themes`] — 37 curated presets in Lace's five menu groups.
//! - [`skin`] *(feature `gpui-kit`)* — the bridge: `apply("dracula", cx)`
//!   paints a running gpui-kit app with Lace's tokens and installs the dock
//!   styles below.
//! - [`base_style`] *(feature `gpui-kit`)* — LaceStyle's flat widget layer:
//!   derived outlines, state steps, focus ring, scrollbar and slider mixes.
//! - [`button`] *(feature `gpui-kit`)* — theme-driven button halos: an accent
//!   hover glow plus a denser press glow from one call, no view state needed.
//! - [`geometry`] *(feature `gpui-kit`)* — an application-side dock skin:
//!   gaps, rounded panels, outlines, shadow/glow and configurable splitters.
//! - [`edge_tabs`] *(feature `gpui-kit`)* — Lace's dock tab strip: outlines,
//!   the accent stripe, overflow, close and pin buttons.
//! - [`theme_json`] *(feature `gpui-kit`)* — theme files in and out: Lace's
//!   own five-seed form and gpui-kit's `ThemeSet`.
//! - [`overrides`] *(feature `gpui-kit`)* — a sparse set of colour-role
//!   changes on top of a resolved theme, checked and bounded by the
//!   rulebook.
//! - [`placeholder`] *(feature `gpui-kit`)* — the Lace-styled stand-in for a
//!   panel a saved layout names and this build cannot construct.
//! - [`sidebar`] *(feature `gpui-kit`)* — auto-hide sidebars with peek,
//!   pin/unpin, drag-to-dock and Lace's three focus modes.
//! - [`floating`] *(feature `gpui-kit`)* — the whole-pane drag preview and
//!   Lace's five-target drop overlay.
//! - [`dock_icons`] *(feature `gpui-kit`)* — Lace's tabler dock icons.
//! - [`icons`] *(feature `gpui-kit`)* — the icon provider: named SVG icon
//!   sets an app registers, looked up by name (the dock icons are one).
//!
//! `docs/QUICKREF.md` and `docs/ARCHITECTURE.md` give the API at a glance
//! and show how the pieces fit together.
//!
//! ```
//! // The colour core alone:
//! let tokens = lace_gpui::build(lace_gpui::themes::by_name("dracula").unwrap());
//! assert!(!tokens.is_light);
//!
//! // WCAG body text on the panel, enforced by the engine:
//! let ratio = lace_gpui::color::contrast_ratio(tokens.text, tokens.panel_bg);
//! assert!(ratio > 4.5);
//! ```
//!
//! ## Fidelity
//!
//! Faithful port of Lace 0.9.7's build path with two documented
//! simplifications, both in the README: gpui has no Qt palette roles, so the
//! Fusion bevel tokens ride along unused; and status colours gain a small
//! visibility floor Lace applies at a different layer.

#[cfg(all(feature = "gpui-kit", not(any(feature = "gpui-fast", feature = "gpui-pre"))))]
compile_error!(
    "lace-gpui: pick a GPUI backend: enable `gpui-fast` (recommended) or `gpui-pre`, not `gpui-kit` alone"
);

pub mod color;
pub mod contrast;
pub mod engine;
pub mod themes;

#[cfg(feature = "gpui-kit")]
pub mod base_style;

#[cfg(feature = "gpui-kit")]
pub mod button;

#[cfg(feature = "gpui-kit")]
pub mod skin;

#[cfg(feature = "gpui-kit")]
pub mod theme_json;

#[cfg(feature = "gpui-kit")]
pub mod overrides;

#[cfg(feature = "gpui-kit")]
pub mod placeholder;

#[cfg(feature = "gpui-kit")]
pub mod modern;

#[cfg(feature = "gpui-kit")]
pub mod geometry;

#[cfg(feature = "gpui-kit")]
pub mod edge_tabs;
#[cfg(feature = "gpui-kit")]
pub mod dock_icons;
#[cfg(feature = "gpui-kit")]
pub mod icons;
#[cfg(feature = "gpui-kit")]
pub mod sidebar;
#[cfg(feature = "gpui-kit")]
pub mod edge_bands;
#[cfg(feature = "gpui-kit")]
pub mod floating;
#[cfg(feature = "gpui-kit")]
pub mod restore;

/// Lace `Tokens` → syntax palette derivation and GPUI `HighlightTheme`
/// installation (Mordant integration, Phase 1).
#[cfg(all(feature = "gpui-kit", feature = "mordant"))]
pub mod syntax;

/// Native GPUI Markdown surface on the Mordant backend (feature `mordant`):
/// `MarkdownView`, `ChatMarkdown`, shared code styling, frontmatter cards and
/// native MathML layout. Also enabled by the headless `mordant-export` and
/// `mordant-harness` features for pure `lace-markdown` export/harness
/// re-exports without requiring a GPUI backend.
#[cfg(any(feature = "mordant", feature = "mordant-export", feature = "mordant-harness"))]
pub mod markdown;

#[cfg(feature = "gpui-kit")]
mod typography;

/// The Lace release this crate was ported from.
pub const LACE_VERSION: &str = "0.9.7";

pub use contrast::{audit, enforce, separation_target, EXPLICIT_MAX_DE, LIGHT_SURFACE_SCALE};
pub use engine::{build, spec_from_hex, ThemeSpec, Tokens};
pub use themes::{by_name, ALL};

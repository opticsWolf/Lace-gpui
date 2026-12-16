//! A sparse set of colour-role changes on top of a resolved theme.
//!
//! `{"base": "midnight", "accent": "#ff9a00", "border": "#3a3a3a"}` is the
//! whole idea: name the gpui-kit colour roles you want different, and let
//! Lace derive and check everything else. Roles are gpui-kit `ThemeColor`
//! fields, so what a host writes is what its widgets see.
//!
//! Three things happen to each override, in this order:
//!
//! 1. It is written into the token its role names, through the same
//!    [`Ref::set`](crate::contrast::Ref::set) the rulebook uses, so Lace's
//!    shared colour lists (the text colour is also the title text, the accent
//!    is also the selection fill) stay in step.
//! 2. Lace's rule for that pair — the WCAG floor for text and UI, the
//!    lightness floor for a surface — is checked against the *resolved*
//!    theme, so a colour is measured on what it is actually drawn on.
//! 3. A miss is corrected within
//!    [`EXPLICIT_MAX_DE`](crate::contrast::EXPLICIT_MAX_DE), Lace's bound for
//!    a colour its author pinned: enough to lift a near-miss, not enough to
//!    replace the author's choice. The change is reported, not hidden.
//!
//! Nothing can be overridden that Lace derives from something else (see
//! [`UNSUPPORTED`]), and a name no theme role has is reported rather than
//! ignored. Problems are values; this module never panics on a theme file.

use serde_json::{Map, Value};

use crate::color::{self, Rgba};
use crate::contrast::{self, Ref};
use crate::engine::{build, Explicit, ThemeSpec, Tokens};
use crate::theme_json::ThemeJsonError;

/// How far a corrected override may move: Lace's bound for a colour the
/// theme's author pinned.
pub use crate::contrast::EXPLICIT_MAX_DE;

/// Roles a theme file may not override, with the reason.
///
/// Each one is a gpui-kit colour with no token of its own in Lace: it is
/// composed from other roles, so pinning it here would be overwritten by the
/// next derivation step.
pub const UNSUPPORTED: &[(&str, &str)] = &[
    (
        "input",
        "Lace derives the control edge from the input fill; override `secondary` or `border`",
    ),
    (
        "list_active",
        "a selection wash derived from the accent; override `accent` or `selection`",
    ),
    (
        "table_active",
        "a selection wash derived from the accent; override `accent` or `selection`",
    ),
    (
        "table_head",
        "follows the title strip; override `tab_bar`",
    ),
    (
        "tab_bar_segmented",
        "follows the title strip; override `tab_bar`",
    ),
];

/// Every gpui-kit `ThemeColor` role, so a name that is not one of them is
/// reported as unknown rather than unsupported.
const KNOWN: &[&str] = &[
    "accent", "accent_foreground", "accordion", "background", "border", "button", "button_active",
    "button_danger", "button_danger_active", "button_danger_foreground", "button_danger_hover",
    "button_foreground", "button_hover", "button_info", "button_info_active",
    "button_info_foreground", "button_info_hover", "button_primary", "button_primary_active",
    "button_primary_foreground", "button_primary_hover", "button_secondary",
    "button_secondary_active", "button_secondary_foreground", "button_secondary_hover",
    "button_success", "button_success_active", "button_success_foreground",
    "button_success_hover", "button_warning", "button_warning_active",
    "button_warning_foreground", "button_warning_hover", "caret", "chart_1", "chart_2", "chart_3",
    "chart_4", "chart_5", "chart_bearish", "chart_bullish", "chart_grid", "danger",
    "danger_active", "danger_foreground", "danger_hover", "description_list_label",
    "description_list_label_foreground", "drag_border", "drop_target", "foreground", "group_box",
    "group_box_foreground", "info", "info_active", "info_foreground", "info_hover", "input",
    "link", "link_active", "link_hover", "list", "list_active", "list_active_border", "list_even",
    "list_head", "list_highlight_foreground", "list_hover", "muted", "muted_foreground",
    "overlay", "popover", "popover_foreground", "primary", "primary_active", "primary_foreground",
    "primary_hover", "progress_bar", "ring", "scrollbar", "scrollbar_thumb",
    "scrollbar_thumb_hover", "secondary", "secondary_active", "secondary_foreground",
    "secondary_hover", "selection", "sidebar", "sidebar_accent", "sidebar_accent_foreground",
    "sidebar_border", "sidebar_foreground", "sidebar_primary", "sidebar_primary_foreground",
    "skeleton", "slider_bar", "slider_thumb", "status_bar", "status_bar_border", "success",
    "success_active", "success_foreground", "success_hover", "switch", "switch_thumb", "tab",
    "tab_active", "tab_active_foreground", "tab_bar", "tab_bar_segmented", "tab_foreground",
    "table", "table_active", "table_active_border", "table_even", "table_foot",
    "table_foot_foreground", "table_head", "table_head_foreground", "table_hover",
    "table_row_border", "title_bar", "title_bar_border", "warning", "warning_active",
    "warning_foreground", "warning_hover", "window_border",
];

/// Where an override is written.
#[derive(Clone, Copy)]
enum Target {
    /// A token the contrast rulebook names, written through its `Ref` so the
    /// shared colour lists follow.
    Canon(Ref),
    /// A token no rule names; written straight into the field.
    Field(fn(&mut Tokens, Rgba)),
}

/// The rule Lace holds the overridden pair to.
#[derive(Clone, Copy)]
enum Check {
    /// WCAG floor of `role` against the token `on` names.
    Contrast(contrast::Role, Ref),
    /// Lightness floor of the surface against the token `parent` names.
    Separation(contrast::SepRole, Ref),
    /// The status visibility floor, against the canvas and the panel.
    Status,
}

/// One overridable role: its names, where it lands, and what it must pass.
struct Rule {
    names: &'static [&'static str],
    target: Target,
    checks: &'static [Check],
}

use Check::{Contrast, Separation, Status};
use contrast::{Role, SepRole};
use Ref as T;

/// The role table. Aliases share a row because they share a Lace token: the
/// title strip *is* the tab bar, and the dock-tab text *is* the muted text.
const RULES: &[Rule] = &[
    Rule { names: &["background"], target: Target::Canon(T::CanvasBg), checks: &[] },
    Rule {
        names: &["foreground"],
        target: Target::Canon(T::Text),
        checks: &[Contrast(Role::Text, T::CanvasBg), Contrast(Role::Text, T::PanelBg)],
    },
    Rule {
        names: &["muted_foreground", "tab_foreground", "sidebar_foreground", "table_head_foreground"],
        target: Target::Canon(T::TextMuted),
        checks: &[Contrast(Role::Muted, T::PanelBg)],
    },
    Rule {
        names: &["tab_active_foreground", "sidebar_primary_foreground", "title_bar_foreground"],
        target: Target::Canon(T::TextActive),
        checks: &[Contrast(Role::Text, T::PanelBg)],
    },
    Rule {
        names: &["accent", "primary", "button_primary", "progress_bar", "slider_thumb",
                 "list_active_border", "table_active_border", "sidebar_accent_foreground",
                 "list_highlight_foreground"],
        target: Target::Canon(T::AccentColor),
        checks: &[Contrast(Role::Ui, T::TabBgNormal), Contrast(Role::Ui, T::CanvasBg)],
    },
    Rule {
        names: &["accent_foreground", "primary_foreground", "button_primary_foreground"],
        target: Target::Canon(T::HighlightedText),
        checks: &[Contrast(Role::OnAccent, T::Highlight)],
    },
    Rule {
        names: &["border", "window_border", "scrollbar_thumb", "table_row_border",
                 "sidebar_border", "status_bar_border", "chart_grid"],
        target: Target::Canon(T::BorderColor),
        checks: &[Contrast(Role::Border, T::PanelBg)],
    },
    Rule {
        names: &["ring", "drag_border"],
        target: Target::Canon(T::FocusBorder),
        checks: &[Contrast(Role::Ui, T::CanvasBg)],
    },
    Rule {
        names: &["secondary", "button", "button_secondary", "switch_thumb"],
        target: Target::Canon(T::ButtonBg),
        checks: &[Separation(SepRole::Surface, T::PanelBg)],
    },
    Rule {
        names: &["tab_bar", "tab", "title_bar", "list_head", "table_head", "description_list_label"],
        target: Target::Canon(T::TabBgNormal),
        checks: &[Separation(SepRole::Surface, T::PanelBg)],
    },
    Rule {
        names: &["tab_active", "list", "table", "accordion", "group_box", "sidebar_primary",
                 "status_bar", "overlay"],
        target: Target::Canon(T::PanelBg),
        checks: &[Separation(SepRole::Surface, T::CanvasBg)],
    },
    Rule {
        names: &["popover"],
        target: Target::Canon(T::TooltipBg),
        checks: &[Separation(SepRole::Surface, T::PanelBg)],
    },
    Rule {
        names: &["popover_foreground"],
        target: Target::Canon(T::TooltipText),
        checks: &[Contrast(Role::Text, T::TooltipBg)],
    },
    Rule {
        names: &["danger", "button_danger"],
        target: Target::Canon(T::Error),
        checks: &[Status],
    },
    Rule { names: &["warning", "button_warning"], target: Target::Canon(T::Warning), checks: &[Status] },
    Rule {
        names: &["success", "button_success", "chart_bullish"],
        target: Target::Canon(T::Success),
        checks: &[Status],
    },
    Rule { names: &["info", "button_info"], target: Target::Canon(T::Info), checks: &[Status] },
    Rule { names: &["chart_bearish"], target: Target::Canon(T::Error), checks: &[Status] },
    Rule {
        names: &["selection", "drop_target"],
        target: Target::Canon(T::Highlight),
        checks: &[],
    },
    Rule {
        names: &["skeleton", "muted", "slider_bar", "switch"],
        target: Target::Field(|tokens, c| tokens.color_mid = c),
        checks: &[],
    },
    Rule {
        names: &["sidebar"],
        target: Target::Field(|tokens, c| tokens.sidebar_bg = c),
        checks: &[],
    },
    Rule {
        names: &["list_even", "table_even"],
        target: Target::Field(|tokens, c| tokens.alternate_base = c),
        checks: &[],
    },
];

/// What a theme file asked for that Lace could not do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverrideProblem {
    /// Not a gpui-kit colour role.
    Unknown { role: String },
    /// A role Lace derives from another, with the reason.
    Unsupported { role: String, why: &'static str },
    /// A value that is not a colour.
    NotAColour { role: String, value: String },
    /// A base theme name that is not one of the curated presets.
    UnknownBase { name: String },
    /// The same role named twice.
    Repeated { role: String },
}

impl std::fmt::Display for OverrideProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown { role } => write!(f, "`{role}` is not a theme colour role"),
            Self::Unsupported { role, why } => write!(f, "`{role}`: {why}"),
            Self::NotAColour { role, value } => write!(f, "`{role}` = {value}: not a colour"),
            Self::UnknownBase { name } => write!(f, "`{name}` is not a curated theme name"),
            Self::Repeated { role } => write!(f, "`{role}` is named more than once"),
        }
    }
}

/// One override, after Lace's checks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppliedOverride {
    /// The role name as the file wrote it.
    pub role: &'static str,
    /// What the file asked for.
    pub asked: Rgba,
    /// What was published, which differs when a rule had to be met.
    pub published: Rgba,
}

impl AppliedOverride {
    /// Whether Lace's bounded correction moved the colour.
    pub fn corrected(&self) -> bool {
        self.asked != self.published
    }
}

/// What applying a set of overrides did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverrideReport {
    /// Every override that landed, in file order.
    pub applied: Vec<AppliedOverride>,
    /// Everything that could not be applied.
    pub problems: Vec<OverrideProblem>,
}

impl OverrideReport {
    /// The overrides a rule had to move, for a status line.
    pub fn corrected(&self) -> Vec<AppliedOverride> {
        self.applied.iter().copied().filter(|a| a.corrected()).collect()
    }
}

/// A parsed set of role overrides, ready to apply.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThemeOverrides {
    /// The curated theme the overrides sit on, when the file named one.
    base: Option<String>,
    entries: Vec<(&'static str, Rgba)>,
    problems: Vec<OverrideProblem>,
}

impl ThemeOverrides {
    /// Parse `{"base": "midnight", "accent": "#ff9a00"}`, or `{}` for an
    /// override set that changes nothing.
    ///
    /// `base` takes either a curated theme name (`"dark"`) or a canvas colour
    /// (`"#101014"`) — a name wins when both could be read, since only a
    /// theme name is ever spelled without a `#`. `extends` names a theme and
    /// nothing else, for a file that wants to be unambiguous.
    pub fn parse(text: &str) -> Result<Self, ThemeJsonError> {
        let value: Value =
            serde_json::from_str(text).map_err(|e| ThemeJsonError::Syntax(e.to_string()))?;
        let Value::Object(map) = value else {
            return Err(ThemeJsonError::Shape(
                "expected an object of role -> colour".into(),
            ));
        };
        Self::from_map(&map)
    }

    /// The same parse, from an object already in hand.
    pub fn from_map(map: &Map<String, Value>) -> Result<Self, ThemeJsonError> {
        let mut overrides = Self::default();
        for (key, value) in map {
            let Value::String(text) = value else {
                overrides.problems.push(OverrideProblem::NotAColour {
                    role: key.clone(),
                    value: value.to_string(),
                });
                continue;
            };
            match key.as_str() {
                "base" | "extends" => {
                    if key == "base" {
                        if let Some(colour) = crate::theme_json::parse_colour(text) {
                            overrides.push(key, colour);
                            continue;
                        }
                    }
                    if crate::themes::by_name(text).is_some() {
                        overrides.base = Some(text.clone());
                    } else {
                        overrides.problems.push(OverrideProblem::UnknownBase {
                            name: text.clone(),
                        });
                    }
                }
                _ => {
                    let Some(colour) = crate::theme_json::parse_colour(text) else {
                        overrides.problems.push(OverrideProblem::NotAColour {
                            role: key.clone(),
                            value: text.clone(),
                        });
                        continue;
                    };
                    overrides.push(key, colour);
                }
            }
        }
        Ok(overrides)
    }

    /// Record one role override, or why it cannot be one.
    /// Record one role override, or why it cannot be one.
    fn push(&mut self, role: &str, colour: Rgba) {
        // `base` doubles as the canvas seed, as it does in a theme file.
        let role = if role == "base" { "background" } else { role };
        let Some(rule) = RULES.iter().find(|r| r.names.contains(&role)) else {
            self.problems
                .push(match UNSUPPORTED.iter().find(|(name, _)| *name == role) {
                    Some((name, why)) => OverrideProblem::Unsupported {
                        role: (*name).to_owned(),
                        why,
                    },
                    // A gpui-kit role Lace has no token for, or a name that is
                    // not a role at all: tell them apart, a host usually cares
                    // which of its own keys is wrong.
                    None if KNOWN.contains(&role) => OverrideProblem::Unsupported {
                        role: role.to_owned(),
                        why: "Lace derives this one from the seeds",
                    },
                    None => OverrideProblem::Unknown {
                        role: role.to_owned(),
                    },
                });
            return;
        };
        let name = *rule.names.first().expect("every rule has a name");
        // Report a role named twice (an alias may land on the same row as
        // another key): the last one wins, silently otherwise.
        if self.entries.iter().any(|(named, _)| *named == name) {
            self.problems.push(OverrideProblem::Repeated {
                role: role.to_owned(),
            });
        }
        self.entries.retain(|(named, _)| *named != name);
        self.entries.push((name, colour));
    }

    /// The curated theme the overrides sit on, when the file named one.
    pub fn base_name(&self) -> Option<&str> {
        self.base.as_deref()
    }

    /// Whether this set changes nothing.
    pub fn is_noop(&self) -> bool {
        self.entries.is_empty() && self.base.is_none()
    }

    /// What could not be read while parsing.
    pub fn problems(&self) -> &[OverrideProblem] {
        &self.problems
    }

    /// The role names this set overrides, for a status line.
    pub fn roles(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.entries.iter().map(|(role, _)| *role)
    }
}

/// Resolve `base` plus `overrides` into the theme to publish.
///
/// Pure: it builds the tokens, writes each override into them, holds every
/// overridden pair to Lace's rule and reports what it changed. A host
/// publishes the result through [`crate::skin`], which is what makes
/// `ThemeColor`, the widget palettes and the dock styles all follow.
pub fn resolve(base: &ThemeSpec, overrides: &ThemeOverrides) -> (ThemeSpec, Tokens, OverrideReport) {
    let mut report = OverrideReport {
        applied: Vec::new(),
        problems: overrides.problems.clone(),
    };
    let spec = match overrides.base_name() {
        Some(name) => match crate::themes::by_name(name) {
            Some(spec) => *spec,
            None => {
                // Parsing already refused an unknown name; a `ThemeOverrides`
                // built by hand can still carry one.
                report.problems.push(OverrideProblem::UnknownBase {
                    name: name.to_owned(),
                });
                *base
            }
        },
        None => *base,
    };
    let mut tokens = build(&spec);
    // An override names one role, so the shared lists that belong to *other*
    // roles must not follow it: pinning `border` leaves the focus ring alone,
    // and pinning `foreground` leaves the tooltip text alone.
    let explicit = Explicit {
        tooltip_text: true,
        focus_border_color: true,
        ..Explicit::default()
    };

    for (role, asked) in &overrides.entries {
        let Some(rule) = RULES
            .iter()
            .find(|rule| rule.names.first() == Some(role))
        else {
            continue;
        };
        write(rule.target, &mut tokens, *asked, &explicit);
        let published = hold(rule, &mut tokens, *asked, &explicit, &spec);
        report.applied.push(AppliedOverride {
            role,
            asked: *asked,
            published,
        });
    }
    (spec, tokens, report)
}

/// Write `colour` into the token a rule names.
fn write(target: Target, tokens: &mut Tokens, colour: Rgba, explicit: &Explicit) {
    match target {
        Target::Canon(r) => r.set(tokens, colour, explicit),
        Target::Field(set) => set(tokens, colour),
    }
}

fn opaque(background: Rgba, canvas: Rgba) -> Rgba {
    if background[3] < 255 {
        color::composite(background, canvas)
    } else {
        background
    }
}

fn lightness_gap(a: Rgba, b: Rgba) -> f64 {
    (color::to_oklch(a).0 - color::to_oklch(b).0).abs()
}

/// Hold the overridden pair to Lace's rule, correcting within
/// [`EXPLICIT_MAX_DE`]. Returns the colour that ended up in the token.
fn hold(
    rule: &Rule,
    tokens: &mut Tokens,
    asked: Rgba,
    explicit: &Explicit,
    spec: &ThemeSpec,
) -> Rgba {
    let canvas = tokens.canvas_bg;
    let mut published = asked;
    for check in rule.checks {
        let want = match *check {
            Check::Contrast(role, surface) => {
                // Text may be translucent; measure it over what it sits on.
                let background = opaque(surface.get(tokens), canvas);
                let floor = contrast::contrast_target(role, spec.contrast);
                if color::contrast_ratio(published, background) >= floor {
                    continue;
                }
                // A hair past the floor, as the rulebook does, so the audit's
                // rounding cannot read the result short.
                color::ensure_contrast(published, background, floor + 0.02)
            }
            Check::Separation(role, parent) => {
                let parent = opaque(parent.get(tokens), canvas);
                let floor = contrast::separation_target(role, spec.depth, canvas);
                if lightness_gap(published, parent) >= floor {
                    continue;
                }
                match reach(published, parent, floor) {
                    Some(want) => want,
                    None => continue,
                }
            }
            Check::Status => {
                let floor = contrast::status_target(canvas);
                let bgs = [canvas, tokens.panel_bg];
                let min = bgs
                    .iter()
                    .map(|bg| color::contrast_ratio(published, *bg))
                    .fold(f64::INFINITY, f64::min);
                if min >= floor {
                    continue;
                }
                // The panel is the quieter of the two grounds on a dark
                // canvas, so it drives the move.
                let driver = if color::is_dark(canvas) {
                    tokens.panel_bg
                } else {
                    canvas
                };
                color::ensure_contrast(published, driver, floor + 0.02)
            }
        };
        // The bound is what keeps the override the author's colour: a big
        // miss is met part of the way, not replaced. Measured from what the
        // file asked for, not from the last correction, so two rules cannot
        // add up to twice the move.
        let bounded = color::toward(asked, want, EXPLICIT_MAX_DE);
        if bounded == published {
            continue;
        }
        write(rule.target, tokens, bounded, explicit);
        published = bounded;
    }
    published
}

/// The nearest colour to `surface` that stands `floor` off `parent`, on the
/// side `surface` already sits. `None` when no lightness reaches it.
fn reach(surface: Rgba, parent: Rgba, floor: f64) -> Option<Rgba> {
    let (ls, cs, hs) = color::to_oklch(surface);
    let lp = color::to_oklch(parent).0;
    let sign: f64 = if ls > lp { 1.0 } else { -1.0 };
    let mut aim = floor + 0.004;
    while aim < 0.4 {
        let want = color::from_oklch_a(lp + sign * aim, cs, hs, surface[3]);
        if lightness_gap(want, parent) >= floor {
            return Some(want);
        }
        aim += 0.004;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme_json::spec_json;
    use crate::themes::by_name;

    fn resolve_on(base: &str, json: &str) -> (Tokens, OverrideReport) {
        let overrides = ThemeOverrides::parse(json).unwrap();
        let (_, tokens, report) = resolve(by_name(base).unwrap(), &overrides);
        (tokens, report)
    }

    #[test]
    fn valid_overrides_land_where_the_roles_point() {
        let (tokens, report) = resolve_on(
            "midnight",
            r##"{"accent": "#ff9a00", "border": "#3a3a3a", "tab_bar": "#11121a"}"##,
        );
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!(report.applied.len(), 3);
        // The accent's shared lists follow it: selection fill, tab edge,
        // indicator, splitter hover.
        assert_eq!(tokens.accent_color, tokens.highlight);
        assert_eq!(tokens.tab_border_active, tokens.highlight);
        assert_eq!(tokens.splitter_handle_hover, tokens.highlight);
        // The border's do not: the focus ring is its own role.
        let base = build(by_name("midnight").unwrap());
        assert_eq!(tokens.focus_border_color, base.focus_border_color);
        // The strip is the colour asked for, or as near as its separation
        // floor allowed.
        assert_eq!(tokens.tab_bg_normal, report.applied[2].published);
        let floor = contrast::separation_target(
            SepRole::Surface,
            crate::engine::Depth::Subtle,
            tokens.canvas_bg,
        );
        assert!(
            lightness_gap(tokens.tab_bg_normal, tokens.panel_bg) + 1e-9 >= floor,
            "the strip must stand off the panel"
        );
    }

    #[test]
    fn unknown_and_unsupported_roles_are_reported_not_panics() {
        let overrides = ThemeOverrides::parse(
            r##"{"accent": "#ff9a00", "bogus_role": "#ffffff", "input": "#333333"}"##,
        )
        .unwrap();
        assert_eq!(overrides.roles().count(), 1);
        assert!(matches!(
            overrides.problems()[0],
            OverrideProblem::Unknown { .. }
        ));
        assert!(matches!(
            overrides.problems()[1],
            OverrideProblem::Unsupported { .. }
        ));
        // And the theme still resolves with the one role it could apply.
        let (tokens, report) = resolve_on("midnight", r##"{"bogus_role": "#ffffff"}"##);
        assert_eq!(report.applied.len(), 0);
        assert_eq!(tokens.fingerprint(), build(by_name("midnight").unwrap()).fingerprint());
    }

    #[test]
    fn a_low_contrast_override_is_corrected_within_the_bound() {
        // Midnight's panel is near black; a near-black text colour misses the
        // body floor badly, and may only move EXPLICIT_MAX_DE.
        let (tokens, report) = resolve_on("midnight", r##"{"foreground": "#181a22"}"##);
        let applied = report.applied[0];
        assert!(applied.corrected(), "expected a correction, got {applied:?}");
        assert_eq!(tokens.text, applied.published);
        // Bounded: nowhere near the 7:1 the theme's own text has, but past
        // where it started.
        let mut asked = applied.asked;
        asked[3] = 255;
        let moved = color::delta_e(asked, applied.published);
        assert!(moved > 0.0 && moved <= EXPLICIT_MAX_DE + 1e-9, "moved {moved}");
        let floor = contrast::contrast_target(Role::Text, crate::engine::Contrast::Normal);
        assert!(color::contrast_ratio(applied.published, tokens.panel_bg) > color::contrast_ratio(asked, tokens.panel_bg));
        assert!(
            color::contrast_ratio(applied.published, tokens.panel_bg) < floor,
            "a pinned colour is allowed to stay short of the floor"
        );
    }

    #[test]
    fn an_override_that_already_passes_is_left_exactly_alone() {
        let (tokens, report) = resolve_on("midnight", r##"{"foreground": "#e8e8f0"}"##);
        assert_eq!(report.corrected(), Vec::new());
        assert_eq!(tokens.text, [0xe8, 0xe8, 0xf0, 255]);
    }

    #[test]
    fn a_surface_override_keeps_its_lightness_floor() {
        // The tab strip set to the panel colour: no separation at all, so it
        // must be pushed off it, but not far.
        let (tokens, report) = resolve_on("midnight", r##"{"tab_bar": "#11151f"}"##);
        let applied = report.applied[0];
        assert!(applied.corrected());
        let floor = contrast::separation_target(SepRole::Surface, crate::engine::Depth::Subtle, tokens.canvas_bg);
        assert!(lightness_gap(tokens.tab_bg_normal, tokens.panel_bg) + 1e-9 >= floor * 0.5);
        assert!(color::delta_e(applied.asked, applied.published) <= EXPLICIT_MAX_DE + 1e-9);
    }

    #[test]
    fn a_base_theme_can_carry_the_overrides() {
        let overrides = ThemeOverrides::parse(r##"{"base": "dracula", "accent": "#ff9a00"}"##).unwrap();
        assert_eq!(overrides.base_name(), Some("dracula"));
        let (spec, tokens, _) = resolve(by_name("midnight").unwrap(), &overrides);
        assert_eq!(spec.name, "dracula");
        assert_ne!(tokens.canvas_bg, by_name("midnight").unwrap().base);
    }

    #[test]
    fn base_reads_as_a_colour_or_a_theme_name() {
        let canvas = ThemeOverrides::parse(r##"{"base": "#101014"}"##).unwrap();
        assert_eq!(canvas.base_name(), None);
        assert_eq!(canvas.roles().next(), Some("background"));
        let named = ThemeOverrides::parse(r##"{"base": "dark"}"##).unwrap();
        assert_eq!(named.base_name(), Some("dark"));
        let bad = ThemeOverrides::parse(r##"{"extends": "no_such_theme"}"##).unwrap();
        assert_eq!(
            bad.problems(),
            &[OverrideProblem::UnknownBase {
                name: "no_such_theme".into()
            }]
        );
    }

    #[test]
    fn errors_are_values() {
        assert!(matches!(
            ThemeOverrides::parse("[]"),
            Err(ThemeJsonError::Shape(_))
        ));
        let overrides = ThemeOverrides::parse(r##"{"accent": "not a colour", "ring": 7}"##).unwrap();
        assert_eq!(
            overrides.problems(),
            &[
                OverrideProblem::NotAColour {
                    role: "accent".into(),
                    value: "not a colour".into()
                },
                OverrideProblem::NotAColour {
                    role: "ring".into(),
                    value: "7".into()
                },
            ]
        );
        assert!(overrides.is_noop());
    }

    #[test]
    fn a_repeated_role_is_reported_and_the_last_wins() {
        let overrides = ThemeOverrides::parse(r##"{"accent": "#112233", "primary": "#445566"}"##).unwrap();
        assert_eq!(
            overrides.problems(),
            &[OverrideProblem::Repeated {
                role: "primary".into()
            }]
        );
        let (tokens, report) = resolve_on("midnight", r##"{"accent": "#112233", "primary": "#ff9a00"}"##);
        assert_eq!(tokens.accent_color, [0xff, 0x9a, 0x00, 255]);
        assert_eq!(report.applied.len(), 1);
        assert_eq!(report.applied[0].role, "accent");
    }

    #[test]
    fn the_spec_an_override_resolves_on_is_still_exportable() {
        // A host that saves the palette it applied needs the spec and the
        // tokens to name the same theme.
        let overrides = ThemeOverrides::parse(r##"{"accent": "#ff9a00"}"##).unwrap();
        let (spec, tokens, report) = resolve(by_name("violet_haze").unwrap(), &overrides);
        assert_eq!(crate::theme_json::parse_one(&spec_json(&spec)).unwrap(), spec);
        // The spec names the theme that was overridden; the tokens carry the
        // override, so the palette a host builds from the pair matches what
        // is on screen.
        assert_eq!(spec, *by_name("violet_haze").unwrap());
        assert_eq!(tokens.accent_color, report.applied[0].published);
    }
}

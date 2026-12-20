//! Conversion report for lossy theme imports and exports.

use serde::{Deserialize, Serialize};

use super::palette::Color;

/// A Syntect/VSCode token background that `SyntaxPalette` / GPUI cannot carry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DroppedTokenBackground {
    /// Semantic role whose resolved style carried the background.
    pub role: String,
    pub color: Color,
}

/// A numeric GPUI font weight that Syntect can only express as bold/not bold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeightCollapse {
    pub role: String,
    /// Original numeric weight.
    pub original_weight: u16,
    /// True when it mapped to Syntect `BOLD`, false when it collapsed to normal.
    pub bold: bool,
}

/// A role that had no direct scope match and was inferred from a fallback.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InferredRole {
    pub role: String,
    /// Fallback role key, or `"foreground"` for the editor foreground.
    pub source: String,
}

/// Everything approximate or lost in a conversion.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversionReport {
    pub dropped_token_backgrounds: Vec<DroppedTokenBackground>,
    pub weights_collapsed_to_bold: Vec<WeightCollapse>,
    pub inferred_roles: Vec<InferredRole>,
    pub defaulted_gpui_only_roles: Vec<String>,
    pub warnings: Vec<String>,
}

impl ConversionReport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.dropped_token_backgrounds.is_empty()
            && self.weights_collapsed_to_bold.is_empty()
            && self.inferred_roles.is_empty()
            && self.defaulted_gpui_only_roles.is_empty()
            && self.warnings.is_empty()
    }

    pub fn push_warning(&mut self, warning: impl Into<String>) {
        let warning = warning.into();
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    pub fn push_dropped_background(&mut self, role: impl Into<String>, color: Color) {
        let role = role.into();
        if !self
            .dropped_token_backgrounds
            .iter()
            .any(|item| item.role == role && item.color == color)
        {
            self.dropped_token_backgrounds.push(DroppedTokenBackground { role, color });
        }
    }

    pub fn push_weight_collapse(&mut self, role: impl Into<String>, original_weight: u16, bold: bool) {
        let role = role.into();
        if !self
            .weights_collapsed_to_bold
            .iter()
            .any(|item| item.role == role && item.original_weight == original_weight)
        {
            self.weights_collapsed_to_bold.push(WeightCollapse {
                role,
                original_weight,
                bold,
            });
        }
    }

    pub fn push_inferred(&mut self, role: impl Into<String>, source: impl Into<String>) {
        let role = role.into();
        let source = source.into();
        if !self
            .inferred_roles
            .iter()
            .any(|item| item.role == role && item.source == source)
        {
            self.inferred_roles.push(InferredRole { role, source });
        }
    }

    pub fn push_defaulted_gpui_only(&mut self, role: impl Into<String>) {
        let role = role.into();
        if !self.defaulted_gpui_only_roles.contains(&role) {
            self.defaulted_gpui_only_roles.push(role);
        }
    }

    /// Merge another report into this one, preserving first-seen order.
    pub fn merge(&mut self, other: ConversionReport) {
        for item in other.dropped_token_backgrounds {
            self.push_dropped_background(item.role, item.color);
        }
        for item in other.weights_collapsed_to_bold {
            self.push_weight_collapse(item.role, item.original_weight, item.bold);
        }
        for item in other.inferred_roles {
            self.push_inferred(item.role, item.source);
        }
        for role in other.defaulted_gpui_only_roles {
            self.push_defaulted_gpui_only(role);
        }
        for warning in other.warnings {
            self.push_warning(warning);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_repeated_entries() {
        let mut r = ConversionReport::new();
        r.push_dropped_background("string", Color::rgb(1, 2, 3));
        r.push_dropped_background("string", Color::rgb(1, 2, 3));
        r.push_inferred("keyword", "foreground");
        r.push_inferred("keyword", "foreground");
        r.push_defaulted_gpui_only("hint");
        r.push_defaulted_gpui_only("hint");
        r.push_warning("same");
        r.push_warning("same");
        assert_eq!(r.dropped_token_backgrounds.len(), 1);
        assert_eq!(r.inferred_roles.len(), 1);
        assert_eq!(r.defaulted_gpui_only_roles.len(), 1);
        assert_eq!(r.warnings.len(), 1);
        assert!(!r.is_empty());
    }
}

//! Semantic role ↔ TextMate scope table.
//!
//! [`RoleMapping::scopes`] drives `SyntaxPalette -> Syntect Theme` generation
//! and is ordered **specific before broad** so a broad `string` or `keyword`
//! rule never wins over `string.regexp` or `keyword.operator`.
//!
//! [`RoleMapping::probes`] is the inverse table: an ordered list of full
//! TextMate scope stacks (root container first) tried in order to find the
//! rule a `.tmTheme` / VSCode theme gives a role. When none matches,
//! [`RoleMapping::fallbacks`] supplies the documented fallback chain before
//! falling back to the editor foreground.

use super::palette::SyntaxRole;

/// Scope table entry for one semantic role.
#[derive(Clone, Copy, Debug)]
pub struct RoleMapping {
    pub role: SyntaxRole,
    /// GPUI/Zed semantic key, e.g. `comment.doc`.
    pub key: &'static str,
    /// TextMate scopes emitted for this role, specific before broad.
    pub scopes: &'static [&'static str],
    /// Ordered probe stacks for inverse conversion (root first, leaf last).
    pub probes: &'static [&'static [&'static str]],
    /// Ordered fallback roles when no probe matches.
    pub fallbacks: &'static [SyntaxRole],
    /// True for roles with no standard TextMate equivalent (GPUI-only).
    pub gpui_only: bool,
}

/// Look up a role's mapping.
pub fn mapping(role: SyntaxRole) -> &'static RoleMapping {
    &MAPPINGS[role.index()]
}

/// The complete mapping table, in `SyntaxRole::ALL` order.
pub const MAPPINGS: [RoleMapping; 41] = [
    // 0 attribute
    RoleMapping {
        role: SyntaxRole::Attribute,
        key: "attribute",
        scopes: &["entity.other.attribute-name"],
        probes: &[&[
            "text.html.basic",
            "meta.tag.html",
            "entity.other.attribute-name.html",
        ]],
        fallbacks: &[SyntaxRole::Tag],
        gpui_only: false,
    },
    // 1 boolean
    RoleMapping {
        role: SyntaxRole::Boolean,
        key: "boolean",
        scopes: &["constant.language.boolean", "constant.language"],
        probes: &[&["source.rust", "constant.language.boolean.rust"]],
        fallbacks: &[SyntaxRole::Constant],
        gpui_only: false,
    },
    // 2 comment
    RoleMapping {
        role: SyntaxRole::Comment,
        key: "comment",
        scopes: &["comment.block", "comment.line", "comment"],
        probes: &[
            &["source.rust", "comment.block.rust"],
            &["source.rust", "comment.line.rust"],
        ],
        fallbacks: &[],
        gpui_only: false,
    },
    // 3 comment.doc
    RoleMapping {
        role: SyntaxRole::CommentDoc,
        key: "comment.doc",
        scopes: &["comment.block.documentation", "comment.line.documentation"],
        probes: &[
            &["source.rust", "comment.block.documentation.rust"],
            &["source.rust", "comment.line.documentation.rust"],
        ],
        fallbacks: &[SyntaxRole::Comment],
        gpui_only: false,
    },
    // 4 constant
    RoleMapping {
        role: SyntaxRole::Constant,
        key: "constant",
        scopes: &["support.constant", "entity.name.constant", "constant"],
        probes: &[
            &["source.rust", "constant.other.rust"],
            &["source.rust", "support.constant.rust"],
        ],
        fallbacks: &[SyntaxRole::Number],
        gpui_only: false,
    },
    // 5 constructor
    RoleMapping {
        role: SyntaxRole::Constructor,
        key: "constructor",
        scopes: &[
            "entity.name.function.constructor",
            "support.function.constructor",
        ],
        probes: &[
            &["source.rust", "entity.name.function.constructor.rust"],
            &["source.rust", "support.function.constructor.rust"],
        ],
        fallbacks: &[SyntaxRole::Function, SyntaxRole::Type],
        gpui_only: false,
    },
    // 6 embedded
    RoleMapping {
        role: SyntaxRole::Embedded,
        key: "embedded",
        scopes: &["meta.embedded"],
        probes: &[&["source.rust", "meta.embedded.rust"]],
        fallbacks: &[],
        gpui_only: false,
    },
    // 7 emphasis
    RoleMapping {
        role: SyntaxRole::Emphasis,
        key: "emphasis",
        scopes: &["markup.italic"],
        probes: &[&["text.html.markdown", "markup.italic.markdown"]],
        fallbacks: &[],
        gpui_only: false,
    },
    // 8 emphasis.strong
    RoleMapping {
        role: SyntaxRole::EmphasisStrong,
        key: "emphasis.strong",
        scopes: &["markup.bold"],
        probes: &[&["text.html.markdown", "markup.bold.markdown"]],
        fallbacks: &[],
        gpui_only: false,
    },
    // 9 enum
    RoleMapping {
        role: SyntaxRole::Enum,
        key: "enum",
        scopes: &["entity.name.type.enum", "support.type.enum"],
        probes: &[
            &["source.rust", "entity.name.type.enum.rust"],
            &["source.rust", "support.type.enum.rust"],
        ],
        fallbacks: &[SyntaxRole::Type],
        gpui_only: false,
    },
    // 10 function
    RoleMapping {
        role: SyntaxRole::Function,
        key: "function",
        scopes: &[
            "entity.name.function",
            "support.function",
            "variable.function",
            "meta.function-call",
        ],
        probes: &[
            &["source.rust", "entity.name.function.rust"],
            &["source.rust", "support.function.rust"],
            &["source.rust", "variable.function.rust"],
        ],
        fallbacks: &[],
        gpui_only: false,
    },
    // 11 hint (GPUI-only)
    RoleMapping {
        role: SyntaxRole::Hint,
        key: "hint",
        scopes: &[],
        probes: &[],
        fallbacks: &[],
        gpui_only: true,
    },
    // 12 keyword
    RoleMapping {
        role: SyntaxRole::Keyword,
        key: "keyword",
        scopes: &[
            "keyword.control",
            "keyword.other",
            "storage.modifier",
            "storage.type.function",
            "storage.type.class",
            "storage.type.struct",
            "storage.type.enum",
            "storage.type.trait",
            "storage.type.impl",
            "storage.type.interface",
            "storage.type.type",
            "storage.type.module",
            "storage.type.namespace",
            "storage.type.let",
            "storage.type.var",
            "storage.type.const",
            "keyword",
        ],
        probes: &[
            &["source.rust", "keyword.control.rust"],
            &["source.rust", "keyword.other.rust"],
            &["source.rust", "storage.modifier.rust"],
        ],
        fallbacks: &[],
        gpui_only: false,
    },
    // 13 label
    RoleMapping {
        role: SyntaxRole::Label,
        key: "label",
        scopes: &["entity.name.label"],
        probes: &[&["source.rust", "entity.name.label.rust"]],
        fallbacks: &[],
        gpui_only: false,
    },
    // 14 link_text
    RoleMapping {
        role: SyntaxRole::LinkText,
        key: "link_text",
        scopes: &["markup.link", "string.other.link.title"],
        probes: &[
            &["text.html.markdown", "markup.link.markdown"],
            &["source.rust", "string.other.link.title.rust"],
        ],
        fallbacks: &[],
        gpui_only: false,
    },
    // 15 link_uri
    RoleMapping {
        role: SyntaxRole::LinkUri,
        key: "link_uri",
        scopes: &["markup.underline.link"],
        probes: &[&["text.html.markdown", "markup.underline.link.markdown"]],
        fallbacks: &[SyntaxRole::LinkText],
        gpui_only: false,
    },
    // 16 number
    RoleMapping {
        role: SyntaxRole::Number,
        key: "number",
        scopes: &["constant.numeric"],
        probes: &[&["source.rust", "constant.numeric.rust"]],
        fallbacks: &[SyntaxRole::Constant],
        gpui_only: false,
    },
    // 17 operator
    RoleMapping {
        role: SyntaxRole::Operator,
        key: "operator",
        scopes: &["keyword.operator"],
        probes: &[&["source.rust", "keyword.operator.rust"]],
        fallbacks: &[SyntaxRole::Keyword],
        gpui_only: false,
    },
    // 18 predictive (GPUI-only)
    RoleMapping {
        role: SyntaxRole::Predictive,
        key: "predictive",
        scopes: &[],
        probes: &[],
        fallbacks: &[],
        gpui_only: true,
    },
    // 19 preproc
    RoleMapping {
        role: SyntaxRole::Preproc,
        key: "preproc",
        scopes: &["keyword.control.import", "meta.preprocessor"],
        probes: &[
            &["source.rust", "keyword.control.import.rust"],
            &["source.rust", "meta.preprocessor.rust"],
        ],
        fallbacks: &[SyntaxRole::Keyword],
        gpui_only: false,
    },
    // 20 primary (GPUI-only)
    RoleMapping {
        role: SyntaxRole::Primary,
        key: "primary",
        scopes: &[],
        probes: &[],
        fallbacks: &[],
        gpui_only: true,
    },
    // 21 property
    RoleMapping {
        role: SyntaxRole::Property,
        key: "property",
        scopes: &[
            "variable.other.member",
            "variable.other.property",
            "support.variable.property",
            "meta.mapping.key",
        ],
        probes: &[
            &["source.rust", "variable.other.member.rust"],
            &["source.rust", "variable.other.property.rust"],
            &["source.json", "support.variable.property.json"],
            &["source.json", "meta.mapping.key.json"],
        ],
        fallbacks: &[SyntaxRole::Variable],
        gpui_only: false,
    },
    // 22 punctuation
    RoleMapping {
        role: SyntaxRole::Punctuation,
        key: "punctuation",
        scopes: &["punctuation"],
        probes: &[&["source.rust", "punctuation.rust"]],
        fallbacks: &[],
        gpui_only: false,
    },
    // 23 punctuation.bracket
    RoleMapping {
        role: SyntaxRole::PunctuationBracket,
        key: "punctuation.bracket",
        scopes: &[
            "punctuation.section.group",
            "punctuation.section.block",
            "punctuation.section.braces",
            "punctuation.section.parens",
            "punctuation.section.brackets",
            "punctuation.section",
            "punctuation.definition.block",
            "punctuation.definition.bracket",
            "punctuation.bracket",
        ],
        probes: &[
            &["source.rust", "punctuation.section.block.rust"],
            &["source.rust", "punctuation.definition.block.rust"],
            &["source.rust", "punctuation.bracket.rust"],
        ],
        fallbacks: &[SyntaxRole::Punctuation],
        gpui_only: false,
    },
    // 24 punctuation.delimiter
    RoleMapping {
        role: SyntaxRole::PunctuationDelimiter,
        key: "punctuation.delimiter",
        scopes: &[
            "punctuation.separator",
            "punctuation.terminator",
            "punctuation.delimiter",
        ],
        probes: &[
            &["source.rust", "punctuation.separator.rust"],
            &["source.rust", "punctuation.terminator.rust"],
        ],
        fallbacks: &[SyntaxRole::Punctuation],
        gpui_only: false,
    },
    // 25 punctuation.list_marker
    RoleMapping {
        role: SyntaxRole::PunctuationListMarker,
        key: "punctuation.list_marker",
        scopes: &["markup.list"],
        probes: &[&["text.html.markdown", "markup.list.markdown"]],
        fallbacks: &[SyntaxRole::Punctuation],
        gpui_only: false,
    },
    // 26 punctuation.special
    RoleMapping {
        role: SyntaxRole::PunctuationSpecial,
        key: "punctuation.special",
        scopes: &["punctuation.special"],
        probes: &[&["source.rust", "punctuation.special.rust"]],
        fallbacks: &[SyntaxRole::Punctuation],
        gpui_only: false,
    },
    // 27 string
    RoleMapping {
        role: SyntaxRole::String,
        key: "string",
        scopes: &["string.quoted", "string.unquoted", "string"],
        probes: &[
            &["source.rust", "string.quoted.double.rust"],
            &["source.rust", "string.unquoted.rust"],
        ],
        fallbacks: &[],
        gpui_only: false,
    },
    // 28 string.escape
    RoleMapping {
        role: SyntaxRole::StringEscape,
        key: "string.escape",
        scopes: &["constant.character.escape", "string.escape"],
        probes: &[
            &["source.rust", "constant.character.escape.rust"],
            &["source.rust", "string.escape.rust"],
        ],
        fallbacks: &[SyntaxRole::String],
        gpui_only: false,
    },
    // 29 string.regex
    RoleMapping {
        role: SyntaxRole::StringRegex,
        key: "string.regex",
        scopes: &["string.regexp", "string.regex"],
        probes: &[
            &["source.rust", "string.regexp.rust"],
            &["source.rust", "string.regex.rust"],
        ],
        fallbacks: &[SyntaxRole::String],
        gpui_only: false,
    },
    // 30 string.special
    RoleMapping {
        role: SyntaxRole::StringSpecial,
        key: "string.special",
        scopes: &["string.special", "string.other"],
        probes: &[
            &["source.rust", "string.special.rust"],
            &["source.rust", "string.other.rust"],
        ],
        fallbacks: &[SyntaxRole::String],
        gpui_only: false,
    },
    // 31 string.special.symbol
    RoleMapping {
        role: SyntaxRole::StringSpecialSymbol,
        key: "string.special.symbol",
        scopes: &[
            "constant.other.symbol",
            "constant.other.placeholder",
            "string.special.symbol",
        ],
        probes: &[
            &["source.rust", "constant.other.symbol.rust"],
            &["source.rust", "constant.other.placeholder.rust"],
            &["source.rust", "string.special.symbol.rust"],
        ],
        fallbacks: &[SyntaxRole::StringSpecial, SyntaxRole::String],
        gpui_only: false,
    },
    // 32 tag
    RoleMapping {
        role: SyntaxRole::Tag,
        key: "tag",
        scopes: &["entity.name.tag"],
        probes: &[&[
            "text.html.basic",
            "meta.tag.html",
            "entity.name.tag.html",
        ]],
        fallbacks: &[],
        gpui_only: false,
    },
    // 33 tag.doctype
    RoleMapping {
        role: SyntaxRole::TagDoctype,
        key: "tag.doctype",
        scopes: &["entity.name.tag.doctype", "meta.doctype", "meta.sgml"],
        probes: &[
            &["text.html.basic", "meta.doctype.html", "entity.name.tag.doctype.html"],
            &["text.html.basic", "meta.sgml.html"],
        ],
        fallbacks: &[SyntaxRole::Tag],
        gpui_only: false,
    },
    // 34 text.code.span
    RoleMapping {
        role: SyntaxRole::TextCodeSpan,
        key: "text.code.span",
        scopes: &["markup.raw.inline", "markup.inline.raw"],
        probes: &[
            &["text.html.markdown", "markup.raw.inline.markdown"],
            &["text.html.markdown", "markup.inline.raw.markdown"],
        ],
        fallbacks: &[SyntaxRole::TextLiteral],
        gpui_only: false,
    },
    // 35 text.literal
    RoleMapping {
        role: SyntaxRole::TextLiteral,
        key: "text.literal",
        scopes: &["markup.raw.block", "markup.raw"],
        probes: &[
            &["text.html.markdown", "markup.raw.block.markdown"],
            &["text.html.markdown", "markup.raw.markdown"],
        ],
        fallbacks: &[],
        gpui_only: false,
    },
    // 36 title
    RoleMapping {
        role: SyntaxRole::Title,
        key: "title",
        scopes: &["entity.name.section", "markup.heading.markdown", "markup.heading"],
        probes: &[
            &["text.html.markdown", "markup.heading.markdown"],
            &["source.rust", "entity.name.section.rust"],
        ],
        fallbacks: &[],
        gpui_only: false,
    },
    // 37 type
    RoleMapping {
        role: SyntaxRole::Type,
        key: "type",
        scopes: &[
            "entity.name.type.class",
            "entity.name.type.struct",
            "entity.name.type.trait",
            "entity.name.type.interface",
            "entity.other.inherited-class",
            "support.type",
            "support.class",
            "entity.name.type",
            "entity.name.class",
            "entity.name.struct",
            "entity.name.trait",
            "entity.name.interface",
            "storage.type.primitive",
            "storage.type.builtin",
            "storage.type",
        ],
        probes: &[
            &["source.rust", "entity.name.type.class.rust"],
            &["source.rust", "support.type.rust"],
            &["source.rust", "storage.type.primitive.rust"],
        ],
        fallbacks: &[],
        gpui_only: false,
    },
    // 38 variable
    RoleMapping {
        role: SyntaxRole::Variable,
        key: "variable",
        scopes: &["variable.other.readwrite", "variable"],
        probes: &[
            &["source.rust", "variable.other.readwrite.rust"],
            &["source.rust", "variable.rust"],
        ],
        fallbacks: &[],
        gpui_only: false,
    },
    // 39 variable.special
    RoleMapping {
        role: SyntaxRole::VariableSpecial,
        key: "variable.special",
        scopes: &["variable.language"],
        probes: &[&["source.rust", "variable.language.rust"]],
        fallbacks: &[SyntaxRole::Variable],
        gpui_only: false,
    },
    // 40 variant
    RoleMapping {
        role: SyntaxRole::Variant,
        key: "variant",
        scopes: &["entity.name.type.variant", "constant.other.enum"],
        probes: &[
            &["source.rust", "entity.name.type.variant.rust"],
            &["source.rust", "constant.other.enum.rust"],
        ],
        fallbacks: &[SyntaxRole::Constant, SyntaxRole::Type],
        gpui_only: false,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_aligned_with_roles_and_keys() {
        assert_eq!(MAPPINGS.len(), 41);
        for role in SyntaxRole::ALL {
            let m = mapping(role);
            assert_eq!(m.role, role);
            assert_eq!(m.key, role.key());
            if m.gpui_only {
                assert!(m.scopes.is_empty());
                assert!(m.probes.is_empty());
            } else {
                assert!(!m.scopes.is_empty(), "{} has no scopes", m.key);
                assert!(!m.probes.is_empty(), "{} has no probes", m.key);
            }
            for stack in m.probes {
                assert!(!stack.is_empty());
            }
        }
        let gpui_only: Vec<_> = MAPPINGS
            .iter()
            .filter(|m| m.gpui_only)
            .map(|m| m.key)
            .collect();
        assert_eq!(gpui_only, ["hint", "predictive", "primary"]);
    }

    #[test]
    fn generation_scopes_are_specific_before_broad() {
        // A broad fallback must come after narrower scopes sharing its prefix.
        let keyword = mapping(SyntaxRole::Keyword).scopes;
        let broad = keyword
            .iter()
            .position(|s| *s == "keyword")
            .expect("broad keyword scope");
        assert!(broad > 0);
        for scope in &keyword[..broad] {
            assert!(scope.starts_with("keyword.") || scope.starts_with("storage."));
        }

        let string = mapping(SyntaxRole::String).scopes;
        assert_eq!(*string.last().unwrap(), "string");
        let literal = mapping(SyntaxRole::TextLiteral).scopes;
        assert_eq!(*literal.last().unwrap(), "markup.raw");
    }
}

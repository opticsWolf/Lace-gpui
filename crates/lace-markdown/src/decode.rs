//! Single-pass CommonMark backslash-escape and HTML character-reference
//! decoding shared by headless text paths (outline titles, export destination
//! policy/output).
//!
//! This mirrors the native GPUI Mordant adapter's `decode_text` behavior: the
//! input is scanned once, and an escaped `&` is consumed as a literal
//! ampersand rather than exposing entity syntax to a later decoding pass. That
//! prevents double-decoding such as `\&amp;` becoming `&`.

/// Decode backslash escapes and HTML character references in a raw text or
/// destination value in a single non-recursive pass.
pub(crate) fn decode_text(raw: &str) -> String {
    if !raw.contains(['\\', '&']) {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 1 < bytes.len()
            && let Some(next) = raw[i + 1..].chars().next()
            && next.is_ascii_punctuation()
        {
            out.push(next);
            i += 1 + next.len_utf8();
            continue;
        }
        if bytes[i] == b'&'
            && let Some((decoded, consumed)) = decoded_entity(&raw[i..])
        {
            out.push_str(&decoded);
            i += consumed;
            continue;
        }
        let ch = raw[i..].chars().next().expect("utf8 boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Decode a single semicolon-terminated numeric or named character reference
/// at the start of `source`. Returns the decoded text and consumed byte count.
fn decoded_entity(source: &str) -> Option<(String, usize)> {
    let candidate = source.strip_prefix('&')?;
    let candidate_end = candidate
        .bytes()
        .position(|byte| byte == b';' || !(byte.is_ascii_alphanumeric() || byte == b'#'))?;
    if candidate.as_bytes()[candidate_end] != b';' {
        return None;
    }
    let semicolon = candidate_end + 1;
    let name = &source[1..=semicolon];
    let decoded = if let Some(number) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X"))
    {
        char::from_u32(u32::from_str_radix(number.strip_suffix(';')?, 16).ok()?)?.to_string()
    } else if let Some(number) = name.strip_prefix('#') {
        char::from_u32(number.strip_suffix(';')?.parse().ok()?)?.to_string()
    } else {
        let entity_name = name.strip_suffix(';')?;
        mordant::util::look_up_html5_entity_by_name(entity_name)?.to_string()
    };
    Some((decoded, semicolon + 1))
}

#[cfg(test)]
mod tests {
    use super::decode_text;

    #[test]
    fn decodes_entities_and_escapes_in_one_pass() {
        assert_eq!(
            decode_text(r"Escaped \&amp; and literal &amp; and \&#65;"),
            "Escaped &amp; and literal & and &#65;"
        );
        assert_eq!(decode_text("&#65; &#x41; &#X42;"), "A A B");
        assert_eq!(
            decode_text(r"Ampersand &amp; and &AMP;"),
            "Ampersand & and &"
        );
        assert_eq!(decode_text(r"escaped \\&amp;"), r"escaped \&");
        assert_eq!(decode_text("&amp;lt;"), "&lt;");
        assert_eq!(decode_text(r"\*escaped\*"), "*escaped*");
        assert_eq!(
            decode_text("unterminated &amp and &#"),
            "unterminated &amp and &#"
        );
        assert_eq!(decode_text("café &eacute;"), "café é");
    }
}

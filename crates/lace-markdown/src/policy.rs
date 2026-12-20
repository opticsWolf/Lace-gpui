//! Shared, GPUI-independent URL/media policy for untrusted Markdown.
//!
//! The same [`MediaPolicy`] type is used by the pure HTML exporter and (via
//! re-export from this crate) by the native GPUI view so rendered conversations
//! and exported HTML permit the same link and image destinations.

/// URL/image scheme policy for untrusted Markdown (such as LLM output).
///
/// The default allows `http`, `https` and `mailto` links plus internal
/// `#fragment` links, and `http`/`https` images. `javascript:`, `data:`,
/// `file:`, other schemes, control/whitespace-containing URLs and relative
/// references are rejected by default.
///
/// [`MediaPolicy::trusted`] disables both filters for an explicit
/// trusted-document mode. Trusting media never changes raw HTML handling,
/// which is controlled separately (for example by
/// `crate::export::RawHtmlPolicy`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaPolicy {
    trusted: bool,
    link_schemes: Vec<String>,
    allow_fragments: bool,
    allow_relative_links: bool,
    image_schemes: Vec<String>,
    allow_relative_images: bool,
}

impl Default for MediaPolicy {
    fn default() -> Self {
        Self {
            trusted: false,
            link_schemes: vec!["http".into(), "https".into(), "mailto".into()],
            allow_fragments: true,
            allow_relative_links: false,
            image_schemes: vec!["http".into(), "https".into()],
            allow_relative_images: false,
        }
    }
}

impl MediaPolicy {
    /// Explicit trusted-document mode: no link/image filtering.
    pub fn trusted() -> Self {
        Self {
            trusted: true,
            ..Self::default()
        }
    }

    pub fn is_trusted(&self) -> bool {
        self.trusted
    }

    /// Add an allowed link scheme (case-insensitive, with or without `:`).
    pub fn allow_link_scheme(mut self, scheme: impl AsRef<str>) -> Self {
        let scheme = scheme
            .as_ref()
            .trim()
            .trim_end_matches(':')
            .to_ascii_lowercase();
        if !scheme.is_empty() && !self.link_schemes.contains(&scheme) {
            self.link_schemes.push(scheme);
        }
        self
    }

    /// Whether `#fragment` links authored in Markdown are allowed.
    ///
    /// Generated footnote anchors and backlinks emitted by the HTML exporter
    /// are document-internal markup and are not filtered by this setting.
    pub fn allow_fragments(mut self, allow: bool) -> Self {
        self.allow_fragments = allow;
        self
    }

    /// Whether relative link references (without a URL scheme) are allowed.
    pub fn allow_relative_links(mut self, allow: bool) -> Self {
        self.allow_relative_links = allow;
        self
    }

    /// Add an allowed image URI scheme (case-insensitive, with or without `:`).
    pub fn allow_image_scheme(mut self, scheme: impl AsRef<str>) -> Self {
        let scheme = scheme
            .as_ref()
            .trim()
            .trim_end_matches(':')
            .to_ascii_lowercase();
        if !scheme.is_empty() && !self.image_schemes.contains(&scheme) {
            self.image_schemes.push(scheme);
        }
        self
    }

    /// Whether relative image references (without a URL scheme) are allowed.
    pub fn allow_relative_images(mut self, allow: bool) -> Self {
        self.allow_relative_images = allow;
        self
    }

    /// Whether a link URL may be drawn/clicked/emitted under this policy.
    pub fn allows_link(&self, url: &str) -> bool {
        self.allows(
            url,
            &self.link_schemes,
            self.allow_fragments,
            self.allow_relative_links,
        )
    }

    /// Whether an image URI may be loaded/emitted under this policy.
    pub fn allows_image(&self, url: &str) -> bool {
        self.allows(url, &self.image_schemes, false, self.allow_relative_images)
    }

    fn allows(
        &self,
        url: &str,
        schemes: &[String],
        allow_fragments: bool,
        allow_relative: bool,
    ) -> bool {
        if self.trusted {
            return true;
        }
        let url = url.trim();
        if url.is_empty() || url.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
            return false;
        }
        if url.starts_with('#') {
            return allow_fragments;
        }

        // Only a colon before any path/query/fragment delimiter introduces a
        // scheme; otherwise the value is a relative reference.
        let delimiter = url.find([':', '/', '?', '#']);
        match delimiter {
            Some(index) if url.as_bytes().get(index) == Some(&b':') => {
                let scheme = &url[..index];
                if scheme.is_empty()
                    || !scheme
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
                {
                    return false;
                }
                let scheme = scheme.to_ascii_lowercase();
                schemes.iter().any(|allowed| allowed == &scheme)
            }
            _ => allow_relative,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MediaPolicy;

    #[test]
    fn media_policy_blocks_unsafe_links_and_images_by_default() {
        let policy = MediaPolicy::default();
        for ok in [
            "https://example.com",
            "http://example.com/a",
            "mailto:user@example.com",
            "#section",
            "HTTPS://EXAMPLE.COM",
        ] {
            assert!(policy.allows_link(ok), "expected allowed link {ok:?}");
        }
        for blocked in [
            "",
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,hi",
            "file:///C:/secret.txt",
            "vbscript:msgbox(1)",
            "/etc/passwd",
            "docs/guide.md",
            "java\nscript:alert(1)",
        ] {
            assert!(
                !policy.allows_link(blocked),
                "expected blocked link {blocked:?}"
            );
        }
        assert!(policy.allows_image("https://example.com/a.png"));
        assert!(policy.allows_image("http://example.com/a.png"));
        assert!(!policy.allows_image("file:///C:/secret.png"));
        assert!(!policy.allows_image("data:image/png;base64,AAAA"));
        assert!(!policy.allows_image("javascript:alert(1)"));
        assert!(!policy.allows_image("relative/image.png"));
        assert!(!policy.allows_image("#fragment"));

        let trusted = MediaPolicy::trusted();
        assert!(trusted.is_trusted());
        assert!(trusted.allows_link("file:///tmp/a"));
        assert!(trusted.allows_image("data:image/png;base64,AAAA"));
        assert!(trusted.allows_link("docs/guide.md"));

        let custom = MediaPolicy::default()
            .allow_relative_links(true)
            .allow_image_scheme("data");
        assert!(custom.allows_link("docs/guide.md"));
        assert!(custom.allows_image("data:image/png;base64,AAAA"));
    }

    #[test]
    fn builder_options_compose_and_are_case_insensitive() {
        let policy = MediaPolicy::default()
            .allow_link_scheme(" FTP: ")
            .allow_image_scheme("DATA")
            .allow_fragments(false)
            .allow_relative_images(true);
        assert!(policy.allows_link("ftp://example.com/a"));
        assert!(policy.allows_link("FTP://example.com/a"));
        assert!(!policy.allows_link("#section"));
        assert!(policy.allows_image("data:image/png;base64,AAAA"));
        assert!(policy.allows_image("images/a.png"));
        assert!(!policy.allows_image("ftp://example.com/a.png"));
        assert!(!policy.allows_link("relative/path.md"));
        // Relative images are link-independent; relative links stay blocked.
        assert!(!policy.allows_link("images/a.png"));
        // Image policies never enable fragment-only images.
        assert!(!policy.allows_image("#section"));
    }

    #[test]
    fn relative_urls_with_scheme_like_prefix_are_relative() {
        let relative = MediaPolicy::default().allow_relative_links(true);
        assert!(relative.allows_link("./a:b"));
        assert!(relative.allows_link("/a/b:c"));
        assert!(relative.allows_link("a?x=1:2"));
        // A malformed scheme before the first delimiter is rejected.
        assert!(!MediaPolicy::default().allows_link("ja va:script"));
        assert!(!MediaPolicy::default().allows_link(":nope"));
    }
}

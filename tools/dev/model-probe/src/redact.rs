//! Credential scrubbing for everything the probe prints or saves.
//!
//! Two leaks are possible and both are cheap to close:
//!
//! 1. **userinfo in a base URL.** `--base-url http://alice:s3cret@host:8080`
//!    is a legal way to pass basic-auth credentials, but the report's `base_url`
//!    is meant to identify an endpoint, not to store a password. The report form
//!    is [`strip_userinfo`]; error details may also embed the URL (a transport
//!    error quotes it), so [`strip_userinfo_in_text`] walks arbitrary text.
//! 2. **the API key itself.** Transport errors quote headers and URLs, and a
//!    misconfigured base URL can easily contain the key in a query string. Every
//!    detail the probe records goes through [`Redactor::redact`], which replaces
//!    the literal secret with `***`, and both final renderings are passed through
//!    it once more as a last line of defence.
//!
//! Deliberately no regex dependency: the URL shape is simple enough to scan for.

/// Replaces the secret with this marker everywhere it is found.
const MASK: &str = "***";

/// The characters that end a URL authority when scanning free text.
///
/// A detail string is prose, not a URL, so the authority ends at whichever of
/// these appears first — whitespace, a path/query/fragment marker, or the
/// punctuation an error message wraps the URL in.
fn ends_authority(character: char) -> bool {
    character.is_whitespace()
        || matches!(
            character,
            '/' | '?' | '#' | '"' | '\'' | '<' | '>' | '\\' | ')' | ']' | '}' | ',' | ';'
        )
}

/// Removes the `user:password@` part of a single URL.
///
/// The behaviour is asserted in the unit tests below and, end to end, in the CLI
/// tests through the report's `base_url` field.
///
/// A string without `scheme://` is returned unchanged: there is nothing to
/// strip from a bare host, and guessing would mangle file paths.
pub(crate) fn strip_userinfo(raw: &str) -> String {
    let Some(scheme_separator) = raw.find("://") else {
        return raw.to_string();
    };
    let authority_start = scheme_separator + 3;
    let after_scheme = &raw[authority_start..];
    // The authority ends at the path, query, fragment — or the end of the string.
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    let Some(at) = authority.rfind('@') else {
        return raw.to_string();
    };
    let mut stripped = String::with_capacity(raw.len());
    stripped.push_str(&raw[..authority_start]);
    stripped.push_str(&authority[at + 1..]);
    stripped.push_str(&after_scheme[authority_end..]);
    stripped
}

/// Removes the userinfo of every `scheme://user:pass@host` URL found in `text`.
///
/// Used on error details, which are prose written by the transport layer and may
/// quote the endpoint they failed to reach.
pub(crate) fn strip_userinfo_in_text(text: &str) -> String {
    let mut stripped = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let Some(scheme_separator) = rest.find("://") else {
            stripped.push_str(rest);
            return stripped;
        };
        let authority_start = scheme_separator + 3;
        stripped.push_str(&rest[..authority_start]);
        let after_scheme = &rest[authority_start..];
        let authority_end = after_scheme
            .find(ends_authority)
            .unwrap_or(after_scheme.len());
        let authority = &after_scheme[..authority_end];
        match authority.rfind('@') {
            Some(at) => stripped.push_str(&authority[at + 1..]),
            None => stripped.push_str(authority),
        }
        rest = &after_scheme[authority_end..];
        if rest.is_empty() {
            return stripped;
        }
    }
}

/// A secret plus the tools to keep it out of the output.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Redactor {
    /// The literal secret to mask, if the environment had one.
    secret: Option<String>,
}

impl Redactor {
    /// Builds a redactor for `secret`; an empty or whitespace secret counts as none.
    pub(crate) fn new(secret: Option<&str>) -> Self {
        let secret = secret
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        Self { secret }
    }

    /// Whether a secret is configured at all.
    pub(crate) fn has_secret(&self) -> bool {
        self.secret.is_some()
    }

    /// Strips embedded userinfo, then masks every literal occurrence of the secret.
    ///
    /// Userinfo goes first: if the secret was *in* the userinfo it is already
    /// gone, and the mask then only has to catch the remaining copies.
    pub(crate) fn redact(&self, text: &str) -> String {
        let mut redacted = strip_userinfo_in_text(text);
        if let Some(secret) = &self.secret {
            // A secret can be percent-encoded inside a URL; mask the encoded form
            // too, otherwise `s3cret` in a query string arrives as `s3cr%65t`.
            redacted = redacted.replace(secret.as_str(), MASK);
            let encoded = percent_encode(secret);
            if encoded != *secret {
                redacted = redacted.replace(&encoded, MASK);
            }
        }
        redacted
    }
}

/// Percent-encodes everything but unreserved characters, the way URLs encode a secret.
fn percent_encode(raw: &str) -> String {
    let mut encoded = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn userinfo_is_stripped_from_a_report_url() {
        assert_eq!(
            strip_userinfo("http://alice:s3cret@127.0.0.1:18080"),
            "http://127.0.0.1:18080"
        );
        assert_eq!(
            strip_userinfo("https://token@example.test/v1/messages"),
            "https://example.test/v1/messages"
        );
    }

    #[test]
    fn a_url_without_userinfo_is_unchanged() {
        assert_eq!(
            strip_userinfo("http://127.0.0.1:18080"),
            "http://127.0.0.1:18080"
        );
        assert_eq!(strip_userinfo("127.0.0.1:18080"), "127.0.0.1:18080");
        assert_eq!(strip_userinfo(""), "");
    }

    #[test]
    fn userinfo_is_stripped_out_of_prose_details() {
        let detail =
            "http://alice:s3cret@127.0.0.1:18080/v1/chat/completions is unreachable: refused";
        assert_eq!(
            strip_userinfo_in_text(detail),
            "http://127.0.0.1:18080/v1/chat/completions is unreachable: refused"
        );
        // Two URLs in one sentence, only one of them with credentials.
        assert_eq!(
            strip_userinfo_in_text("from http://a:b@x.test to http://y.test/z"),
            "from http://x.test to http://y.test/z"
        );
    }

    #[test]
    fn the_secret_is_masked_wherever_it_appears() {
        let redactor = Redactor::new(Some("probe-super-secret"));
        let detail = "the request to http://alice:probe-super-secret@127.0.0.1:1 failed with key probe-super-secret";
        let redacted = redactor.redact(detail);
        assert!(!redacted.contains("probe-super-secret"), "{redacted}");
        assert!(!redacted.contains("alice"), "{redacted}");
        assert!(redacted.contains("127.0.0.1:1"), "{redacted}");
        assert!(redacted.contains(MASK), "{redacted}");
    }

    #[test]
    fn an_empty_secret_is_not_a_secret() {
        let redactor = Redactor::new(Some("   "));
        assert!(!redactor.has_secret());
        assert_eq!(redactor.redact("nothing to hide"), "nothing to hide");
        assert_eq!(Redactor::new(None).redact("still nothing"), "still nothing");
    }

    #[test]
    fn the_percent_encoded_form_of_the_secret_is_masked_too() {
        let secret = "s3cret key/+";
        let redactor = Redactor::new(Some(secret));
        let encoded = percent_encode(secret);
        assert!(encoded.contains("%20"), "{encoded}");
        let redacted = redactor.redact(&format!("?api_key={encoded}"));
        assert!(!redacted.contains(&encoded), "{redacted}");
        assert_eq!(redacted, "?api_key=***");
    }
}

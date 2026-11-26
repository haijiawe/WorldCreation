//! Redaction for the diagnostics package (CAP-114, §4.3).
//!
//! # The four rules
//!
//! §4.3 names what must never leave the repository, and each rule here answers one of
//! them by name. The names are part of the exported `diagnostics.json`, so a reader can
//! tell *which* rule fired instead of trusting a boolean:
//!
//! | rule | what it removes |
//! |------|-----------------|
//! | [`RULE_MODEL_PATH`] | an absolute `.gguf` path → `%MODEL_DIR%/<file>` |
//! | [`RULE_USER_PROFILE`] | `C:\Users\<name>` (and `/home/<name>`, `/Users/<name>`) → `%USERPROFILE%` |
//! | [`RULE_API_KEY`] | `sk-…`, `Bearer …`, and `api_key=…`-shaped values → `%REDACTED%` |
//! | [`RULE_BASE_URL_USERINFO`] | the `user:pass@` part of a URL → `%USERINFO%` |
//!
//! # Why the order is load-bearing
//!
//! A model file usually lives under the user's home. If the home rule ran first, the
//! path would become `%USERPROFILE%\models\q.gguf` — the user is gone but the model
//! name and its directory stay. Model paths are therefore rewritten **first**, so that
//! path collapses to `%MODEL_DIR%/q.gguf` and the home rule has nothing to do.
//!
//! # Why it is a hand-written scanner
//!
//! A regex engine would be a new dependency for four patterns, and the patterns are
//! byte-oriented ASCII in a UTF-8 stream: every match starts and ends on an ASCII byte,
//! so every cut point is a `char` boundary and the untouched multi-byte text stays
//! intact. Slicing `&str` at those offsets cannot panic.
//!
//! # What it deliberately does not promise
//!
//! This is a *package* filter, not a security boundary: a path with a space in it stops
//! the `model-path` scan (the token ends at the space), and a secret that matches none
//! of the four shapes passes through. The verification record says so explicitly.

/// Replacement for a user's home directory prefix.
pub const USER_PLACEHOLDER: &str = "%USERPROFILE%";
/// Replacement for the directory leading to a model file.
pub const MODEL_PLACEHOLDER: &str = "%MODEL_DIR%/";
/// Replacement for a credential value.
pub const KEY_PLACEHOLDER: &str = "%REDACTED%";
/// Replacement for a URL's `user:password@` part.
pub const USERINFO_PLACEHOLDER: &str = "%USERINFO%";

/// Rule name: absolute `.gguf` paths.
pub const RULE_MODEL_PATH: &str = "model-path";
/// Rule name: user home directories.
pub const RULE_USER_PROFILE: &str = "user-profile";
/// Rule name: API keys and bearer tokens.
pub const RULE_API_KEY: &str = "api-key";
/// Rule name: `base_url` userinfo.
pub const RULE_BASE_URL_USERINFO: &str = "base-url-userinfo";

/// What one redaction pass replaced.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RedactionReport {
    /// How many spans were replaced.
    pub applied: u64,
    /// Which rules fired, in application order.
    pub rules: Vec<&'static str>,
}

/// The redactor, configured with the directories that must never appear.
///
/// The pattern rules already cover `C:\Users\<name>`; the configured homes exist for the
/// machine's *actual* profile path, which on a domain profile can be
/// `D:\Profiles\<name>` — a shape no generic pattern knows.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    homes: Vec<String>,
}

impl Redactor {
    /// A redactor with no configured home: patterns only.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A redactor configured from `USERPROFILE` and `HOME`.
    ///
    /// Empty, root-like (`/`, `C:\`) and very short values are ignored: replacing every
    /// `/` in a log would destroy the log without protecting anything.
    #[must_use]
    pub fn from_environment() -> Self {
        let mut redactor = Self::new();
        for name in ["USERPROFILE", "HOME"] {
            if let Ok(value) = std::env::var(name) {
                redactor = redactor.with_home(value);
            }
        }
        redactor
    }

    /// Adds one literal directory to redact.
    #[must_use]
    pub fn with_home(mut self, home: impl AsRef<std::path::Path>) -> Self {
        let home = home.as_ref().to_string_lossy().trim().to_owned();
        if home.len() > 3 && !self.homes.contains(&home) {
            self.homes.push(home);
        }
        // Longest first, so `D:\Profiles\alice` wins over `D:\Profiles\al`.
        self.homes.sort_by_key(|home| std::cmp::Reverse(home.len()));
        self
    }

    /// Applies every rule, in the order documented at module level.
    #[must_use]
    pub fn redact(&self, text: &str) -> (String, RedactionReport) {
        let mut report = RedactionReport::default();
        let mut text = text.to_owned();

        let apply = |rule: &'static str,
                     next: (String, u64),
                     out: &mut String,
                     report: &mut RedactionReport| {
            let (replaced, count) = next;
            *out = replaced;
            if count > 0 {
                report.applied += count;
                if !report.rules.contains(&rule) {
                    report.rules.push(rule);
                }
            }
        };

        let next = model_paths(&text);
        apply(RULE_MODEL_PATH, next, &mut text, &mut report);

        let next = self.user_profiles(&text);
        apply(RULE_USER_PROFILE, next, &mut text, &mut report);

        let next = api_keys(&text);
        apply(RULE_API_KEY, next, &mut text, &mut report);

        let next = base_url_userinfo(&text);
        apply(RULE_BASE_URL_USERINFO, next, &mut text, &mut report);

        (text, report)
    }

    fn user_profiles(&self, text: &str) -> (String, u64) {
        let mut text = text.to_owned();
        let mut total = 0;

        for home in &self.homes {
            let (next, count) = literal_home(&text, home);
            text = next;
            total += count;
            // A log written on Windows escapes backslashes when it logs a JSON blob.
            let escaped = home.replace('\\', "\\\\");
            if escaped != *home {
                let (next, count) = literal_home(&text, &escaped);
                text = next;
                total += count;
            }
        }

        let (next, count) = home_shapes(&text);
        (next, total + count)
    }
}

/// One literal home directory, replaced only at a word boundary.
fn literal_home(text: &str, home: &str) -> (String, u64) {
    let needle = home.as_bytes();
    let bytes = text.as_bytes();
    if needle.is_empty() {
        return (text.to_owned(), 0);
    }

    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut count = 0;

    while index < bytes.len() {
        if bytes[index..].starts_with(needle)
            && word_boundary(bytes, index)
            && ends_at_word_boundary(bytes, index + needle.len())
        {
            out.extend_from_slice(USER_PLACEHOLDER.as_bytes());
            index += needle.len();
            count += 1;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }

    // SAFETY-free by construction: every pushed byte is either copied verbatim or part
    // of an ASCII placeholder inserted at an ASCII match boundary.
    (String::from_utf8_lossy(&out).into_owned(), count)
}

/// `C:\Users\<name>`, `D:/Users/<name>`, `/home/<name>` and `/Users/<name>`.
fn home_shapes(text: &str) -> (String, u64) {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut count = 0;

    while index < bytes.len() {
        if let Some(end) = home_shape_end(bytes, index) {
            out.extend_from_slice(USER_PLACEHOLDER.as_bytes());
            index = end;
            count += 1;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }

    (String::from_utf8_lossy(&out).into_owned(), count)
}

/// If a user-home prefix starts at `at`, the offset just past the user name.
fn home_shape_end(bytes: &[u8], at: usize) -> Option<usize> {
    if !word_boundary(bytes, at) {
        return None;
    }

    // Windows drive form: `C:\Users\name`.
    if at + 3 < bytes.len()
        && bytes[at].is_ascii_alphabetic()
        && bytes[at + 1] == b':'
        && is_separator(bytes[at + 2])
    {
        let after_sep = at + 2 + separator_len(bytes, at + 2);
        if starts_with_ci(bytes, after_sep, "users") {
            let after_users = after_sep + 5;
            if after_users < bytes.len() && is_separator(bytes[after_users]) {
                let start = after_users + separator_len(bytes, after_users);
                let end = segment_end(bytes, start);
                if end > start {
                    return Some(end);
                }
            }
        }
    }

    // POSIX form: `/home/name` or `/Users/name`, but not inside a URL path or a word.
    if bytes[at] == b'/' && !is_word(bytes.get(at.wrapping_sub(1)).copied().unwrap_or(b' ')) {
        for root in ["home", "users"] {
            if starts_with_ci(bytes, at + 1, root) {
                let after_root = at + 1 + root.len();
                if after_root < bytes.len() && is_separator(bytes[after_root]) {
                    let start = after_root + separator_len(bytes, after_root);
                    let end = segment_end(bytes, start);
                    if end > start {
                        return Some(end);
                    }
                }
            }
        }
    }

    None
}

/// Absolute paths that end in `.gguf`, collapsed to `%MODEL_DIR%/<file>`.
fn model_paths(text: &str) -> (String, u64) {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut count = 0;

    while index < bytes.len() {
        if let Some((end, file)) = model_path_at(bytes, index) {
            out.extend_from_slice(MODEL_PLACEHOLDER.as_bytes());
            out.extend_from_slice(file.as_bytes());
            index = end;
            count += 1;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }

    (String::from_utf8_lossy(&out).into_owned(), count)
}

/// If an absolute `.gguf` path starts at `at`, its end offset and its file name.
fn model_path_at(bytes: &[u8], at: usize) -> Option<(usize, String)> {
    if !word_boundary(bytes, at) {
        return None;
    }
    // A path that starts right after a placeholder (`%MODEL_DIR%/x.gguf`) is already
    // redacted: rewriting it again would nest the placeholder and break idempotency.
    if at > 0 && bytes[at - 1] == b'%' {
        return None;
    }

    let absolute = match bytes[at] {
        // `C:\...` or `C:/...`
        drive if drive.is_ascii_alphabetic() => {
            let colon = at + 1;
            colon + 1 < bytes.len() && bytes[colon] == b':' && is_separator(bytes[colon + 1])
        }
        // `\\server\share\...`
        b'\\' => bytes.get(at + 1) == Some(&b'\\'),
        // `/...` but not `//` (a comment) and not mid-word.
        b'/' => {
            !is_word(bytes.get(at.wrapping_sub(1)).copied().unwrap_or(b' '))
                && bytes.get(at + 1) != Some(&b'/')
        }
        _ => false,
    };
    if !absolute {
        return None;
    }

    let mut end = at;
    while end < bytes.len() && !is_delim(bytes[end]) {
        end += 1;
    }
    // A trailing sentence period or comma is punctuation, not part of the path.
    while end > at && matches!(bytes[end - 1], b'.' | b',' | b';' | b':') {
        if bytes[end - 1] == b'.' && ends_with_ci(&bytes[at..end], ".gguf") {
            break;
        }
        end -= 1;
    }
    if !ends_with_ci(&bytes[at..end], ".gguf") {
        return None;
    }

    let mut name_start = end;
    while name_start > at && !is_separator(bytes[name_start - 1]) {
        name_start -= 1;
    }
    if name_start == at {
        return None;
    }

    Some((
        end,
        String::from_utf8_lossy(&bytes[name_start..end]).into_owned(),
    ))
}

/// `sk-…`, `Bearer …` and `key: value` / `key=value` credentials.
fn api_keys(text: &str) -> (String, u64) {
    let mut text = text.to_owned();
    let mut total = 0;

    let (next, count) = sk_tokens(&text);
    text = next;
    total += count;

    let (next, count) = bearer_tokens(&text);
    text = next;
    total += count;

    let (next, count) = key_value_pairs(&text);
    (next, total + count)
}

/// The key names whose value is a credential, longest first so `api_key` wins over
/// `key`-shaped suffixes.
const SECRET_KEYS: [&str; 9] = [
    "authorization",
    "access_token",
    "access-token",
    "api_key",
    "api-key",
    "password",
    "apikey",
    "secret",
    "token",
];

fn sk_tokens(text: &str) -> (String, u64) {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut count = 0;

    while index < bytes.len() {
        if bytes[index..].starts_with(b"sk-") && word_boundary(bytes, index) {
            let mut end = index + 3;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'_' | b'-'))
            {
                end += 1;
            }
            if end - (index + 3) >= 8 {
                out.extend_from_slice(b"sk-");
                out.extend_from_slice(KEY_PLACEHOLDER.as_bytes());
                index = end;
                count += 1;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }

    (String::from_utf8_lossy(&out).into_owned(), count)
}

fn bearer_tokens(text: &str) -> (String, u64) {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut count = 0;

    while index < bytes.len() {
        if starts_with_ci(bytes, index, "bearer") && word_boundary(bytes, index) {
            let after_word = index + 6;
            let mut start = after_word;
            while start < bytes.len() && matches!(bytes[start], b' ' | b'\t') {
                start += 1;
            }
            let mut end = start;
            while end < bytes.len() && is_token_byte(bytes[end]) {
                end += 1;
            }
            if start > after_word && end - start >= 8 {
                out.extend_from_slice(&bytes[index..start]);
                out.extend_from_slice(KEY_PLACEHOLDER.as_bytes());
                index = end;
                count += 1;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }

    (String::from_utf8_lossy(&out).into_owned(), count)
}

fn key_value_pairs(text: &str) -> (String, u64) {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut count = 0;

    while index < bytes.len() {
        let mut matched = None;
        if word_boundary(bytes, index) || (index > 0 && bytes[index - 1] == b'_') {
            for key in SECRET_KEYS {
                if !starts_with_ci(bytes, index, key) {
                    continue;
                }
                let after_key = index + key.len();
                if after_key < bytes.len() && is_word(bytes[after_key]) {
                    continue;
                }
                if let Some((value_start, value_end)) = secret_value(bytes, after_key) {
                    matched = Some((value_start, value_end));
                    break;
                }
            }
        }

        if let Some((value_start, value_end)) = matched {
            out.extend_from_slice(&bytes[index..value_start]);
            out.extend_from_slice(KEY_PLACEHOLDER.as_bytes());
            index = value_end;
            count += 1;
            continue;
        }

        out.push(bytes[index]);
        index += 1;
    }

    (String::from_utf8_lossy(&out).into_owned(), count)
}

/// After a secret key name: `[:=]` (optionally quoted, optionally spaced) and a value.
fn secret_value(bytes: &[u8], mut at: usize) -> Option<(usize, usize)> {
    if at < bytes.len() && matches!(bytes[at], b'"' | b'\'') {
        at += 1;
    }
    while at < bytes.len() && matches!(bytes[at], b' ' | b'\t') {
        at += 1;
    }
    if at >= bytes.len() || !matches!(bytes[at], b':' | b'=') {
        return None;
    }
    at += 1;
    while at < bytes.len() && matches!(bytes[at], b' ' | b'\t') {
        at += 1;
    }
    if at < bytes.len() && matches!(bytes[at], b'"' | b'\'') {
        at += 1;
    }

    let start = at;
    let mut end = at;
    while end < bytes.len() && !is_value_delim(bytes[end]) {
        end += 1;
    }
    if end - start < 6 {
        return None;
    }

    // Already redacted (or another placeholder): leave it alone so the pass is idempotent.
    if bytes[start] == b'%' {
        return None;
    }

    // `Authorization: Bearer <token>`: the scheme word is not the credential; the bearer
    // rule already replaced the token, and replacing the scheme would hide which rule
    // actually fired.
    if bytes[start..end].eq_ignore_ascii_case(b"bearer") {
        return None;
    }

    Some((start, end))
}

/// The `user:pass@` part of a URL.
fn base_url_userinfo(text: &str) -> (String, u64) {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut count = 0;

    while index < bytes.len() {
        if bytes[index..].starts_with(b"://") {
            let start = index + 3;
            let mut end = start;
            let mut has_at = false;
            while end < bytes.len()
                && !is_delim(bytes[end])
                && !matches!(bytes[end], b'/' | b'?' | b'#' | b'@')
            {
                end += 1;
            }
            if end < bytes.len() && bytes[end] == b'@' && end > start {
                has_at = true;
            }
            if has_at && bytes[start] != b'%' {
                out.extend_from_slice(&bytes[index..start]);
                out.extend_from_slice(USERINFO_PLACEHOLDER.as_bytes());
                out.push(b'@');
                index = end + 1;
                count += 1;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }

    (String::from_utf8_lossy(&out).into_owned(), count)
}

fn is_separator(byte: u8) -> bool {
    matches!(byte, b'\\' | b'/')
}

/// One separator, or the `\\` of a JSON-escaped Windows path.
fn separator_len(bytes: &[u8], at: usize) -> usize {
    if bytes[at] == b'/' {
        return 1;
    }
    if bytes.get(at + 1) == Some(&b'\\') {
        2
    } else {
        1
    }
}

fn segment_end(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && !is_separator(bytes[at]) && !is_delim(bytes[at]) && bytes[at] != b'\\'
    {
        at += 1;
    }
    at
}

fn is_delim(byte: u8) -> bool {
    matches!(
        byte,
        b' ' | b'\t'
            | b'\n'
            | b'\r'
            | b'"'
            | b'\''
            | b'`'
            | b','
            | b';'
            | b')'
            | b']'
            | b'}'
            | b'|'
            | b'<'
            | b'>'
    )
}

fn is_value_delim(byte: u8) -> bool {
    is_delim(byte) || matches!(byte, b'&' | b'/' | b'\\' | b'?' | b'#')
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'+' | b'/' | b'-' | b'=')
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn word_boundary(bytes: &[u8], at: usize) -> bool {
    at == 0 || !is_word(bytes[at - 1])
}

fn ends_at_word_boundary(bytes: &[u8], at: usize) -> bool {
    at >= bytes.len() || !is_word(bytes[at])
}

fn starts_with_ci(bytes: &[u8], at: usize, needle: &str) -> bool {
    let needle = needle.as_bytes();
    at + needle.len() <= bytes.len() && bytes[at..at + needle.len()].eq_ignore_ascii_case(needle)
}

fn ends_with_ci(bytes: &[u8], needle: &str) -> bool {
    let needle = needle.as_bytes();
    bytes.len() >= needle.len() && bytes[bytes.len() - needle.len()..].eq_ignore_ascii_case(needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redact(text: &str) -> (String, RedactionReport) {
        Redactor::new().redact(text)
    }

    #[test]
    fn a_windows_user_home_collapses_to_the_placeholder() {
        let (text, report) = redact(r"failed to open C:\Users\alice\AppData\pipe");
        assert_eq!(text, r"failed to open %USERPROFILE%\AppData\pipe");
        assert_eq!(report.applied, 1);
        assert_eq!(report.rules, vec![RULE_USER_PROFILE]);
    }

    #[test]
    fn a_posix_user_home_collapses_to_the_placeholder() {
        let (text, _) = redact("loading /home/alice/.config/worldcreation");
        assert_eq!(text, "loading %USERPROFILE%/.config/worldcreation");

        let (text, _) = redact("loading /Users/alice/Library/Logs/studio.log");
        assert_eq!(text, "loading %USERPROFILE%/Library/Logs/studio.log");
    }

    /// Negative control for the home rule: an ordinary absolute path and a URL path
    /// that merely contains `/Users/` must survive untouched.
    #[test]
    fn ordinary_paths_and_url_paths_are_not_user_homes() {
        let (text, report) = redact(r"D:\WorldCreation\target\debug\studio.exe");
        assert_eq!(text, r"D:\WorldCreation\target\debug\studio.exe");
        assert_eq!(report.applied, 0);

        let (text, report) = redact("see https://example.com/Users/alice/profile");
        assert_eq!(text, "see https://example.com/Users/alice/profile");
        assert_eq!(report.applied, 0);
    }

    #[test]
    fn a_model_file_under_the_home_keeps_neither_the_home_nor_its_directories() {
        let (text, report) = redact(r"loaded C:\Users\alice\models\Qwen3-8B.gguf in 900 ms");
        assert_eq!(text, "loaded %MODEL_DIR%/Qwen3-8B.gguf in 900 ms");
        assert_eq!(report.rules, vec![RULE_MODEL_PATH]);
        assert!(!text.contains("alice"), "the user name must not survive");
        assert!(
            !text.contains("models"),
            "the model's directory must not survive"
        );
    }

    #[test]
    fn a_posix_model_path_is_collapsed_too() {
        let (text, _) = redact("/opt/models/llama-3-8b.gguf");
        assert_eq!(text, "%MODEL_DIR%/llama-3-8b.gguf");
    }

    #[test]
    fn a_gguf_name_without_an_absolute_path_is_not_a_model_path() {
        let (text, report) = redact("downloading qwen3.gguf from the mirror");
        assert_eq!(text, "downloading qwen3.gguf from the mirror");
        assert_eq!(report.applied, 0, "only absolute paths are rewritten");
    }

    #[test]
    fn api_keys_and_bearer_tokens_are_replaced() {
        let (text, report) = redact("key sk-ant-api03-abcdefghijkl used");
        assert_eq!(text, "key sk-%REDACTED% used");
        assert_eq!(report.rules, vec![RULE_API_KEY]);

        let (text, _) = redact("Authorization: Bearer abcdef1234567890");
        assert_eq!(text, "Authorization: Bearer %REDACTED%");

        let (text, _) = redact(r#"config {"api_key": "supersecretvalue"}"#);
        assert_eq!(text, r#"config {"api_key": "%REDACTED%"}"#);

        let (text, _) = redact("ANTHROPIC_API_KEY=abcdef123456");
        assert_eq!(text, "ANTHROPIC_API_KEY=%REDACTED%");
    }

    /// Negative control for the credential rule: prose that merely mentions tokens.
    #[test]
    fn prose_about_tokens_and_short_values_is_left_alone() {
        let (text, report) = redact("usage.output_tokens == 0 means the budget was eaten");
        assert_eq!(text, "usage.output_tokens == 0 means the budget was eaten");
        assert_eq!(report.applied, 0);

        let (text, report) = redact("token: short");
        assert_eq!(text, "token: short");
        assert_eq!(report.applied, 0, "a 5-character value is not a credential");
    }

    #[test]
    fn a_base_url_userinfo_is_replaced_but_the_host_survives() {
        let (text, report) = redact("base_url=https://alice:hunter2@proxy.example.com/v1");
        assert_eq!(text, "base_url=https://%USERINFO%@proxy.example.com/v1");
        assert_eq!(report.rules, vec![RULE_BASE_URL_USERINFO]);
        assert!(!text.contains("hunter2"));
    }

    #[test]
    fn a_url_without_userinfo_is_untouched() {
        let (text, report) = redact("base_url=https://proxy.example.com/v1");
        assert_eq!(text, "base_url=https://proxy.example.com/v1");
        assert_eq!(report.applied, 0);
    }

    #[test]
    fn redaction_is_idempotent() {
        let input = r"user C:\Users\alice ran with sk-ant-abcdefghijkl and C:\Users\alice\m\x.gguf";
        let (once, first) = redact(input);
        let (twice, second) = redact(&once);

        assert_eq!(
            once, twice,
            "a second pass must not rewrite the placeholders"
        );
        assert_eq!(
            second.applied, 0,
            "nothing left to redact after the first pass"
        );
        assert!(first.applied >= 3);
    }

    #[test]
    fn multi_byte_text_around_a_match_is_preserved() {
        let (text, _) = redact("世界：C:\\Users\\alice\\世界 中");
        assert_eq!(text, "世界：%USERPROFILE%\\世界 中");
    }

    #[test]
    fn a_configured_home_with_an_unusual_shape_is_redacted() {
        let redactor = Redactor::new().with_home(r"D:\Profiles\alice");
        let (text, report) = redactor.redact(r"profile dir D:\Profiles\alice\AppData\Roaming");
        assert_eq!(text, r"profile dir %USERPROFILE%\AppData\Roaming");
        assert_eq!(report.rules, vec![RULE_USER_PROFILE]);
    }

    #[test]
    fn an_escaped_windows_home_from_a_json_log_line_is_redacted() {
        let (text, report) = redact(r#"{"dir":"C:\\Users\\alice\\AppData"}"#);
        assert_eq!(text, r#"{"dir":"%USERPROFILE%\\AppData"}"#);
        assert_eq!(report.applied, 1);
    }

    #[test]
    fn a_short_or_root_home_is_ignored() {
        let redactor = Redactor::new().with_home("/");
        let (text, report) = redactor.redact("a/b/c");
        assert_eq!(text, "a/b/c");
        assert_eq!(report.applied, 0);
    }
}

//! 诊断包（diagnostics package）的脱敏处理（CAP-114，§4.3）。
//!
//! # 四条规则
//!
//! §4.3 列明了哪些内容绝不能离开本仓库，这里的每条规则都按名对应其中一条。
//! 这些规则名是导出的 `diagnostics.json` 的一部分，因此读者可以知道*哪条*规则
//! 被触发，而不必依赖一个布尔值：
//!
//! | 规则 | 移除的内容 |
//! |------|-----------------|
//! | [`RULE_MODEL_PATH`] | 绝对的 `.gguf` 路径 → `%MODEL_DIR%/<file>` |
//! | [`RULE_USER_PROFILE`] | `C:\Users\<name>`（以及 `/home/<name>`、`/Users/<name>`）→ `%USERPROFILE%` |
//! | [`RULE_API_KEY`] | `sk-…`、`Bearer …`，以及 `api_key=…` 形式的取值 → `%REDACTED%` |
//! | [`RULE_BASE_URL_USERINFO`] | URL 中的 `user:pass@` 部分 → `%USERINFO%` |
//!
//! # 为什么顺序至关重要
//!
//! 模型文件通常位于用户主目录下。如果主目录规则先执行，路径就会变成
//! `%USERPROFILE%\models\q.gguf` —— 用户没了，但模型名和它所在的目录还在。
//! 因此模型路径**先**被重写，使路径收缩为 `%MODEL_DIR%/q.gguf`，主目录规则
//! 便无事可做。
//!
//! # 为什么采用手写扫描器
//!
//! 为了四个模式引入正则引擎会带来新的依赖，而这些模式都是 UTF-8 流中面向字节的
//! ASCII：每个匹配都起始并结束于一个 ASCII 字节，因此每个切分点都是 `char` 边界，
//! 未被触碰的多字节文本保持完整。按这些偏移切分 `&str` 不会 panic。
//!
//! # 它刻意不承诺什么
//!
//! 这是一个*包级*过滤器，而非安全边界：含空格的路径会让 `model-path` 扫描停止
//! （token 在空格处结束），而不符合这四种形态中任何一种的密钥会原样通过。
//! 验证记录对此有明确说明。

/// 用户主目录前缀的替换占位符。
pub const USER_PLACEHOLDER: &str = "%USERPROFILE%";
/// 指向模型文件所在目录的替换占位符。
pub const MODEL_PLACEHOLDER: &str = "%MODEL_DIR%/";
/// 凭据取值的替换占位符。
pub const KEY_PLACEHOLDER: &str = "%REDACTED%";
/// URL 中 `user:password@` 部分的替换占位符。
pub const USERINFO_PLACEHOLDER: &str = "%USERINFO%";

/// 规则名：绝对的 `.gguf` 路径。
pub const RULE_MODEL_PATH: &str = "model-path";
/// 规则名：用户主目录。
pub const RULE_USER_PROFILE: &str = "user-profile";
/// 规则名：API 密钥与 bearer token。
pub const RULE_API_KEY: &str = "api-key";
/// 规则名：`base_url` 中的 userinfo。
pub const RULE_BASE_URL_USERINFO: &str = "base-url-userinfo";

/// 一次脱敏处理替换了什么。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RedactionReport {
    /// 替换了多少处片段。
    pub applied: u64,
    /// 触发了哪些规则，按应用顺序排列。
    pub rules: Vec<&'static str>,
}

/// 脱敏器，配置了那些绝不能出现的目录。
///
/// 模式规则已经覆盖 `C:\Users\<name>`；配置的主目录用于应对本机*实际*的
/// 配置文件路径——在域配置文件下它可能是 `D:\Profiles\<name>`，这是任何
/// 通用模式都无法识别的形态。
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    homes: Vec<String>,
}

impl Redactor {
    /// 未配置主目录的脱敏器：仅使用模式规则。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 从 `USERPROFILE` 与 `HOME` 配置的脱敏器。
    ///
    /// 空值、根目录式（`/`、`C:\`）以及过短的值会被忽略：替换日志中的每个 `/`
    /// 只会毁掉日志，却保护不了任何东西。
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

    /// 添加一个需要脱敏的字面目录。
    #[must_use]
    pub fn with_home(mut self, home: impl AsRef<std::path::Path>) -> Self {
        let home = home.as_ref().to_string_lossy().trim().to_owned();
        if home.len() > 3 && !self.homes.contains(&home) {
            self.homes.push(home);
        }
        // 最长优先，因此 `D:\Profiles\alice` 会优先于 `D:\Profiles\al` 被处理。
        self.homes.sort_by_key(|home| std::cmp::Reverse(home.len()));
        self
    }

    /// 按模块级文档所述的顺序应用每一条规则。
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
            // 在 Windows 上写日志时，记录 JSON 数据块会对反斜杠进行转义。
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

/// 一个字面主目录，仅在词边界处被替换。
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

    // 从构造上即无需 SAFETY 说明：每个写入的字节要么是原样拷贝的，要么是在 ASCII
    // 匹配边界处插入的 ASCII 占位符的一部分。
    (String::from_utf8_lossy(&out).into_owned(), count)
}

/// `C:\Users\<name>`、`D:/Users/<name>`、`/home/<name>` 以及 `/Users/<name>`。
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

/// 若在 `at` 处起始一个用户主目录前缀，返回刚过用户名的偏移量。
fn home_shape_end(bytes: &[u8], at: usize) -> Option<usize> {
    if !word_boundary(bytes, at) {
        return None;
    }

    // Windows 盘符形式：`C:\Users\name`。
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

    // POSIX 形式：`/home/name` 或 `/Users/name`，但不在 URL 路径内部，也不在单词中间。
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

/// 以 `.gguf` 结尾的绝对路径，收缩为 `%MODEL_DIR%/<file>`。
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

/// 若在 `at` 处起始一个绝对 `.gguf` 路径，返回其结束偏移量与文件名。
fn model_path_at(bytes: &[u8], at: usize) -> Option<(usize, String)> {
    if !word_boundary(bytes, at) {
        return None;
    }
    // 紧接在占位符之后的路径（`%MODEL_DIR%/x.gguf`）已被脱敏：再次重写会嵌套
    // 占位符并破坏幂等性。
    if at > 0 && bytes[at - 1] == b'%' {
        return None;
    }

    let absolute = match bytes[at] {
        // `C:\...` 或 `C:/...`
        drive if drive.is_ascii_alphabetic() => {
            let colon = at + 1;
            colon + 1 < bytes.len() && bytes[colon] == b':' && is_separator(bytes[colon + 1])
        }
        // `\\server\share\...`（UNC 路径）
        b'\\' => bytes.get(at + 1) == Some(&b'\\'),
        // `/...`，但不是 `//`（注释），也不在单词中间。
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
    // 结尾的句点或逗号是标点，不属于路径的一部分。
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

/// `sk-…`、`Bearer …`，以及 `key: value` / `key=value` 形式的凭据。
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

/// 取值为凭据的键名，最长优先，因此 `api_key` 会胜过 `key` 形式的后缀。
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

/// 在密钥名之后：`[:=]`（可选带引号、可选带空格）以及一个取值。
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

    // 已脱敏（或是其它占位符）：保持原样，使这一趟处理具有幂等性。
    if bytes[start] == b'%' {
        return None;
    }

    // `Authorization: Bearer <token>`：方案名不是凭据；bearer 规则已经替换了
    // token，若连方案名也替换，就会掩盖究竟是哪条规则真正触发的。
    if bytes[start..end].eq_ignore_ascii_case(b"bearer") {
        return None;
    }

    Some((start, end))
}

/// URL 中的 `user:pass@` 部分。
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

/// 一个分隔符，或 JSON 转义的 Windows 路径中的 `\\`。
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

    /// 主目录规则的负向对照：一个普通绝对路径，以及一个仅包含 `/Users/` 的 URL
    /// 路径，都必须原样保留、不被改动。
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

    /// 凭据规则的负向对照：仅仅提及 token 的普通文字。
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

//! 请求/回包的形状，全部是纯函数。
//!
//! 和 `crate::anthropic` 的分工一样：这个文件不碰 socket，只把「一次图像请求」写成
//! JSON、把回包里的 base64 解成字节、把字节的魔数认成 `image/png` 这样的类型。因此
//! 它的每一条测试都不需要端口、线程或等待。
//!
//! 两个决定值得写下来：
//!
//! * **格式靠魔数认**，不信服务端自报的 `Content-Type`。真实世界里「说自己返回 png
//!   实际上返回的是一段 HTML 错误页」是常见故障，而 `Content-Type` 是服务端的一句话，
//!   魔数是字节自己。认不出来就报 [`MediaError::UnsupportedMedia`]，不猜。
//! * **只要 `b64_json`**。OpenAI 兼容的 images 端点也可能回一个 `url`；那个 URL 由
//!   对端给，而我们的客户端手里拿着凭据，去 GET 一个对端指定的地址会把凭据带到一个
//!   我们没配过的主机上。所以回包里只有 `url` 时直接拒绝，并在消息里说清楚。

use serde_json::{Value, json};

use super::config::{DEFAULT_SPEECH_VOICE, MediaConfig, PROVIDER_ID};
use super::error::MediaError;
use super::{MediaKind, MediaRequest};

/// 对端错误消息的截断上限。和文本路径的 `DETAIL_LIMIT` 同一个量级。
pub const DETAIL_LIMIT: usize = 240;

/// 图像回包的字节上限。一张 4096² 的 PNG 也远小于这个数。
pub const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
/// 语音回包的字节上限。一小时 mp3 也远小于这个数。
pub const MAX_SPEECH_BYTES: u64 = 16 * 1024 * 1024;

/// 一个 kind 允许的回包字节上限。
#[must_use]
pub const fn max_bytes_for(kind: MediaKind) -> u64 {
    match kind {
        MediaKind::Image => MAX_IMAGE_BYTES,
        MediaKind::Speech => MAX_SPEECH_BYTES,
    }
}

/// 读回包**之前**能接受的长度上限。
///
/// JSON 里的 base64 比原始字节大约多三分之一，外加 JSON 的壳；语音是裸字节。超出这个
/// 数就没有解析的必要了，先拒掉可以少分配一大块内存。
#[must_use]
pub const fn max_body_bytes_for(kind: MediaKind) -> u64 {
    match kind {
        MediaKind::Image => max_bytes_for(kind) * 2,
        MediaKind::Speech => max_bytes_for(kind),
    }
}

/// 图像请求体。
///
/// `n` 固定 1：一次请求一张图是「角色立绘/场景背景」的粒度，而 n>1 会让「一个请求对应
/// 一个资产 id」这件事不再成立。
#[must_use]
pub fn build_image_body(request: &MediaRequest, config: &MediaConfig) -> Value {
    let options = request.image.clone().unwrap_or_default();
    let model = options
        .model
        .clone()
        .unwrap_or_else(|| config.image_model().to_string());

    let mut body = json!({
        "model": model,
        "prompt": request.prompt.trim(),
        "n": 1,
        // 要 base64 而不是 url，理由见模块文档。
        "response_format": "b64_json",
    });
    if let Some(size) = options
        .size
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        body["size"] = json!(size);
    }
    body
}

/// 语音请求体。
#[must_use]
pub fn build_speech_body(request: &MediaRequest, config: &MediaConfig) -> Value {
    let options = request.speech.clone().unwrap_or_default();
    let model = options
        .model
        .clone()
        .unwrap_or_else(|| config.speech_model().to_string());
    let voice = options
        .voice
        .clone()
        .unwrap_or_else(|| DEFAULT_SPEECH_VOICE.to_string());

    let mut body = json!({
        "model": model,
        "input": request.prompt.trim(),
        "voice": voice,
        "response_format": options.format.as_str(),
    });
    if let Some(speed_milli) = options.speed_milli {
        // 仓库里的「固定点整数」惯例：千分数进，浮点只在 wire 上出现一次。
        body["speed"] = json!(f64::from(speed_milli) / 1000.0);
    }
    body
}

/// 从 images 回包里取出字节与对端自报的模型名。
///
/// # Errors
///
/// 回包不是这个形状、base64 解不开、或者只给了 `url` 时都是
/// [`MediaError::BadResponse`]；解出来的字节超过上限是 [`MediaError::TooLarge`]。
pub fn parse_image_response(body: &str) -> Result<(Vec<u8>, Option<String>), MediaError> {
    let value: Value = serde_json::from_str(body).map_err(|error| MediaError::BadResponse {
        detail: format!(
            "the images response is not JSON ({error}): {}",
            truncate(body, DETAIL_LIMIT)
        ),
    })?;

    let provider_model = value
        .get("model")
        .and_then(Value::as_str)
        .map(str::to_string);

    let first = value
        .get("data")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .ok_or_else(|| MediaError::BadResponse {
            detail: format!(
                "the images response carries no data[0]: {}",
                truncate(body, DETAIL_LIMIT)
            ),
        })?;

    if let Some(encoded) = first.get("b64_json").and_then(Value::as_str) {
        let bytes = decode_base64(encoded)?;
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
            return Err(MediaError::TooLarge {
                limit_bytes: MAX_IMAGE_BYTES,
                got_bytes: bytes.len() as u64,
            });
        }
        return Ok((bytes, provider_model));
    }

    if first.get("url").is_some() {
        return Err(MediaError::BadResponse {
            detail: "the provider answered with a url instead of b64_json; this client will not \
                     fetch a provider-chosen url with its credential attached"
                .to_string(),
        });
    }

    Err(MediaError::BadResponse {
        detail: format!(
            "the images response carries neither b64_json nor url: {}",
            truncate(body, DETAIL_LIMIT)
        ),
    })
}

/// 标准 base64 解码（带填充，容忍换行与空白，撞到非字母表字符就拒绝）。
///
/// 自己写而不引 crate：`app-api` 没有 base64 依赖，而 `model-client` 的依赖表是
/// `docs/dependency-rules.json` 审过的，为了几十行解码加一个 crate 不划算。
///
/// # Errors
///
/// 非法字符、非法长度、非法填充都是 [`MediaError::BadResponse`]。
pub fn decode_base64(text: &str) -> Result<Vec<u8>, MediaError> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let mut accumulator: u32 = 0;
    let mut bits: u32 = 0;
    let mut padding: usize = 0;

    for byte in text.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            padding += 1;
            if padding > 2 {
                return Err(MediaError::BadResponse {
                    detail: "base64 payload has more than two padding characters".to_string(),
                });
            }
            continue;
        }
        if padding > 0 {
            return Err(MediaError::BadResponse {
                detail: "base64 payload has data after its padding".to_string(),
            });
        }
        let value = base64_value(byte).ok_or_else(|| MediaError::BadResponse {
            // 不回显那个字符：它可能来自一段被截断的凭据。
            detail: "base64 payload contains a character outside the standard alphabet".to_string(),
        })?;
        accumulator = ((accumulator << 6) | u32::from(value)) & 0x00ff_ffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((accumulator >> bits) & 0xff) as u8);
        }
    }

    // 填充数与剩余位数必须配对：一个 4 字符组解出 3/2/1 字节时，剩余位分别是 0/2/4。
    // 少了这道检查，`aGVsbG8==`（5 字节却写了两条填充）会被当成合法输入悄悄收下。
    if !matches!((padding, bits), (0, 0) | (1, 2) | (2, 4)) {
        return Err(MediaError::BadResponse {
            detail: format!(
                "base64 payload is not canonical: {padding} padding character(s) after {bits} leftover bit(s)"
            ),
        });
    }
    Ok(out)
}

/// 一个 base64 字符的值（标准字母表）。
fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// 从魔数认媒体类型。
///
/// 认不出来返回 `None`——调用方把它变成 [`MediaError::UnsupportedMedia`]，而不是猜一个
/// 后缀存进资产目录。
#[must_use]
pub fn sniff_media_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF8") {
        return Some("image/gif");
    }
    if bytes.starts_with(b"BM") {
        return Some("image/bmp");
    }
    if bytes.len() >= 12 {
        if &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return Some("image/webp");
        }
        if &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
            return Some("audio/wav");
        }
        if &bytes[0..4] == b"OggS" {
            return Some("audio/ogg");
        }
        if &bytes[0..4] == b"fLaC" {
            return Some("audio/flac");
        }
        if &bytes[4..8] == b"ftyp" {
            return Some("audio/mp4");
        }
    }
    if bytes.starts_with(b"ID3") {
        return Some("audio/mpeg");
    }
    // 裸 mp3 帧同步字：11 个 1。
    if bytes.len() >= 2 && bytes[0] == 0xff && (bytes[1] & 0xe0) == 0xe0 {
        return Some("audio/mpeg");
    }
    None
}

/// 媒体类型对应的文件后缀。
///
/// 只认 [`sniff_media_type`] 会返回的那几种；其它一律 `bin`，绝不按对端的话拼后缀。
#[must_use]
pub const fn extension_for(media_type: &str) -> &'static str {
    match media_type.as_bytes() {
        b"image/png" => "png",
        b"image/jpeg" => "jpg",
        b"image/webp" => "webp",
        b"image/gif" => "gif",
        b"image/bmp" => "bmp",
        b"audio/mpeg" => "mp3",
        b"audio/wav" => "wav",
        b"audio/ogg" => "ogg",
        b"audio/flac" => "flac",
        b"audio/mp4" => "m4a",
        _ => "bin",
    }
}

/// 把一段对端文本里的凭据抹掉。
///
/// 空串与 `None` 原样返回；凭据的**任何**长度都替换，不做「太短就不抹」的优化——那是一个
/// 只会在真出事的日志里才被发现的漏洞。
#[must_use]
pub fn redact(text: &str, secret: Option<&str>) -> String {
    match secret.map(str::trim).filter(|value| !value.is_empty()) {
        Some(secret) => text.replace(secret, "<redacted>"),
        None => text.to_string(),
    }
}

/// 从对端的错误回包里取出人话。
#[must_use]
pub fn parse_error_body(body: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return truncate(body.trim(), DETAIL_LIMIT);
    };
    for pointer in ["/error/message", "/error", "/message", "/detail"] {
        match value.pointer(pointer) {
            Some(Value::String(text)) if !text.trim().is_empty() => {
                return truncate(text.trim(), DETAIL_LIMIT);
            }
            _ => {}
        }
    }
    truncate(body.trim(), DETAIL_LIMIT)
}

/// 把「状态码 + 回包」变成错误，凭据先抹再截断。
///
/// 顺序是刻意的：先抹掉再截断，否则截断可能把凭据切成一半留在消息里。
#[must_use]
pub fn error_for_status(status: u16, body: &str, secret: Option<&str>) -> MediaError {
    let detail = parse_error_body(&redact(body, secret));
    MediaError::Http { status, detail }
}

/// 按字符边界截断并加省略号。
#[must_use]
pub fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut out: String = text.chars().take(limit).collect();
    out.push('…');
    out
}

/// 一个媒体类型属于哪个 kind。
#[must_use]
pub fn family_of(media_type: &str) -> MediaKind {
    if media_type.as_bytes().starts_with(b"audio/") {
        MediaKind::Speech
    } else {
        MediaKind::Image
    }
}

/// 把「认出来的类型」和「要的类型」对齐。
///
/// # Errors
///
/// 要图片却收到音频（或反过来）、或者魔数认不出来时是
/// [`MediaError::UnsupportedMedia`]。
pub fn require_kind(kind: MediaKind, bytes: &[u8]) -> Result<&'static str, MediaError> {
    let Some(media_type) = sniff_media_type(bytes) else {
        return Err(MediaError::UnsupportedMedia {
            detail: format!(
                "the {} byte payload has no recognised image or audio signature",
                bytes.len()
            ),
        });
    };
    if family_of(media_type) != kind {
        return Err(MediaError::UnsupportedMedia {
            detail: format!("asked for a {kind} but the provider returned {media_type}"),
        });
    }
    Ok(media_type)
}

/// 这个 crate 在 `health` 里自报的 provider 名（含基址，已 sanitize）。
#[must_use]
pub fn describe_provider(config: &MediaConfig) -> String {
    match config.base_url() {
        Some(base) => format!("{PROVIDER_ID}@{base}"),
        None => PROVIDER_ID.to_string(),
    }
}

/// 一个请求实际会用的模型名（健康检查与资产清单都要记它）。
#[must_use]
pub fn model_for(request: &MediaRequest, config: &MediaConfig) -> String {
    match request.kind {
        MediaKind::Image => request
            .image
            .as_ref()
            .and_then(|options| options.model.clone())
            .unwrap_or_else(|| config.image_model().to_string()),
        MediaKind::Speech => request
            .speech
            .as_ref()
            .and_then(|options| options.model.clone())
            .unwrap_or_else(|| config.speech_model().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DETAIL_LIMIT, MAX_IMAGE_BYTES, decode_base64, error_for_status, extension_for,
        max_body_bytes_for, parse_error_body, parse_image_response, redact, require_kind,
        sniff_media_type, truncate,
    };
    use crate::MediaKind;
    use crate::media::error::MediaError;

    /// 一个 1x1 PNG 的签名段：9 字节，正好 12 个 base64 字符且不需要填充。
    const PNG_BYTES: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00];
    /// 上面那 9 个字节的标准 base64。
    const PNG_B64: &str = "iVBORw0KGgoA";

    #[test]
    fn base64_round_trips_known_vectors() {
        assert_eq!(decode_base64("aGVsbG8=").expect("valid"), b"hello");
        assert_eq!(decode_base64("aGVsbG8h").expect("valid"), b"hello!");
        assert_eq!(decode_base64("").expect("empty is legal"), Vec::<u8>::new());
        // 换行与空格是 base64 常见的换行方式，必须容忍。
        assert_eq!(
            decode_base64("aGVs\nbG8=").expect("newlines are legal"),
            b"hello"
        );
        assert_eq!(decode_base64(PNG_B64).expect("valid"), PNG_BYTES);
    }

    #[test]
    fn base64_refuses_what_it_cannot_decode() {
        for payload in ["aGVsbG8*", "aGVsbG8==", "aGVsbG8=a", "A"] {
            let error = decode_base64(payload).expect_err("must be refused");
            assert!(
                matches!(error, MediaError::BadResponse { .. }),
                "{payload}: {error:?}"
            );
        }
        // 错误消息不回显那个字符：它可能来自一段被截断的凭据。
        let error = decode_base64("aaaa*").expect_err("must be refused");
        assert!(!error.describe().contains('*'));
    }

    #[test]
    fn the_magic_number_wins_over_what_the_provider_claims() {
        assert_eq!(sniff_media_type(PNG_BYTES), Some("image/png"));
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(sniff_media_type(&jpeg), Some("image/jpeg"));
        assert_eq!(
            sniff_media_type(b"RIFF\x24\x00\x00\x00WEBPVP8 "),
            Some("image/webp")
        );
        assert_eq!(
            sniff_media_type(b"RIFF\x24\x00\x00\x00WAVEfmt "),
            Some("audio/wav")
        );
        assert_eq!(
            sniff_media_type(b"OggS\x00\x02\x00\x00\x00\x00\x00\x00"),
            Some("audio/ogg")
        );
        assert_eq!(
            sniff_media_type(b"fLaC\x00\x00\x00\x22\x00\x00\x00\x00"),
            Some("audio/flac")
        );
        assert_eq!(
            sniff_media_type(b"ID3\x04\x00\x00\x00\x00\x00\x00"),
            Some("audio/mpeg")
        );
        assert_eq!(
            sniff_media_type(&[0xff, 0xfb, 0x90, 0x00, 0, 0, 0, 0, 0, 0, 0, 0]),
            Some("audio/mpeg")
        );
        assert_eq!(sniff_media_type(b"0000ftypM4A \x00\x00"), Some("audio/mp4"));
        // 一段 HTML 错误页说自己是 png，也只能被认成「认不出来」。
        assert_eq!(sniff_media_type(b"<!DOCTYPE html><html>"), None);
        assert_eq!(sniff_media_type(b""), None);
    }

    #[test]
    fn the_extension_comes_from_the_sniffed_type_not_from_the_provider() {
        assert_eq!(extension_for("image/png"), "png");
        assert_eq!(extension_for("image/jpeg"), "jpg");
        assert_eq!(extension_for("audio/mpeg"), "mp3");
        assert_eq!(extension_for("text/html"), "bin");
        assert_eq!(extension_for(""), "bin");
    }

    #[test]
    fn a_kind_mismatch_is_refused_rather_than_stored() {
        let audio = b"ID3\x04\x00\x00\x00\x00\x00\x00";
        let error = require_kind(MediaKind::Image, audio).expect_err("audio is not an image");
        assert!(
            matches!(error, MediaError::UnsupportedMedia { .. }),
            "{error:?}"
        );
        assert_eq!(
            require_kind(MediaKind::Speech, audio).expect("audio is speech"),
            "audio/mpeg"
        );
        assert_eq!(
            require_kind(MediaKind::Image, PNG_BYTES).expect("png is an image"),
            "image/png"
        );
    }

    #[test]
    fn an_image_response_yields_bytes_and_the_reported_model() {
        let body = format!(r#"{{"model":"dall-e-3","data":[{{"b64_json":"{PNG_B64}"}}]}}"#);
        let (bytes, model) = parse_image_response(&body).expect("a well formed response");
        assert_eq!(bytes, PNG_BYTES);
        assert_eq!(model.as_deref(), Some("dall-e-3"));
    }

    #[test]
    fn an_image_response_that_is_not_the_protocol_is_refused() {
        for body in [
            "not json at all",
            r#"{"data":[]}"#,
            r#"{"data":[{}]}"#,
            r#"{"data":[{"url":"https://elsewhere.test/a.png"}]}"#,
        ] {
            let error = parse_image_response(body).expect_err("must be refused");
            assert!(
                matches!(error, MediaError::BadResponse { .. }),
                "{body}: {error:?}"
            );
        }
        // 指向别处的 url 必须点名拒绝，而不是悄悄去取。
        let error = parse_image_response(r#"{"data":[{"url":"https://x.test/a.png"}]}"#)
            .expect_err("must be refused");
        assert!(error.describe().contains("url"), "{}", error.describe());
    }

    #[test]
    fn an_oversized_image_payload_is_refused_with_its_limit() {
        // 4/3 膨胀下刚好越过上限的一段合法 base64。
        let encoded = "A".repeat((MAX_IMAGE_BYTES as usize / 3 + 2) * 4);
        let error = decode_base64(&encoded)
            .and_then(|bytes| {
                if bytes.len() as u64 > MAX_IMAGE_BYTES {
                    Err(MediaError::TooLarge {
                        limit_bytes: MAX_IMAGE_BYTES,
                        got_bytes: bytes.len() as u64,
                    })
                } else {
                    Ok(bytes)
                }
            })
            .expect_err("over the limit");
        assert!(matches!(error, MediaError::TooLarge { .. }), "{error:?}");
    }

    #[test]
    fn the_limits_are_per_kind_and_generous_enough_for_the_wire() {
        assert!(max_body_bytes_for(MediaKind::Image) > MAX_IMAGE_BYTES);
        assert_eq!(
            max_body_bytes_for(MediaKind::Speech),
            super::MAX_SPEECH_BYTES
        );
        // 语音比图像小，是编译期事实：写错了 crate 编不过，不用等测试。
        const { assert!(super::MAX_SPEECH_BYTES < MAX_IMAGE_BYTES) };
    }

    #[test]
    fn the_provider_error_message_is_extracted_from_its_json() {
        assert_eq!(
            parse_error_body(r#"{"error":{"message":"billing hard limit reached"}}"#),
            "billing hard limit reached"
        );
        assert_eq!(
            parse_error_body(r#"{"error":"plain string"}"#),
            "plain string"
        );
        assert_eq!(parse_error_body("  </html>  "), "</html>");
        assert_eq!(parse_error_body(""), "");
    }

    #[test]
    fn the_credential_is_scrubbed_before_it_can_reach_a_message() {
        const SENTINEL: &str = "sentinel-key-0f3a9c-do-not-log";
        let body = format!(r#"{{"error":{{"message":"invalid key {SENTINEL}"}}}}"#);
        let error = error_for_status(401, &body, Some(SENTINEL));
        let rendered = error.describe();
        assert!(
            !rendered.contains(SENTINEL),
            "the credential leaked: {rendered}"
        );
        assert!(rendered.contains("<redacted>"), "{rendered}");
        assert!(rendered.contains("invalid key"), "{rendered}");

        // 没有凭据可抹时原样保留，方便看对端到底说了什么。
        assert_eq!(redact("plain", None), "plain");
        assert_eq!(redact(SENTINEL, Some(SENTINEL)), "<redacted>");
    }

    #[test]
    fn scrubbing_happens_before_truncation_so_a_prefix_cannot_survive() {
        const SENTINEL: &str = "sentinel-key-0f3a9c-do-not-log";
        // 让凭据正好跨过截断边界：先脱敏的话，消息里只剩填充与 `<redacted>`；先截断的话，
        // 凭据的前 5 个字符会原样留在消息里。填充长度取得比上限只少 5，就是为了让这两种
        // 顺序给出**可区分**的输出。
        let filler = "x".repeat(DETAIL_LIMIT - 5);
        let body = format!("{filler}{SENTINEL}");
        let error = error_for_status(500, &body, Some(SENTINEL));
        let rendered = error.describe();
        assert!(
            !rendered.contains("senti"),
            "a prefix of the credential survived: {rendered}"
        );
        // 脱敏标记本身也被截断了一部分——这正说明抹除发生在截断之前。
        assert!(rendered.contains("<red"), "{rendered}");
        // 脱敏后仍然超长，所以这里必须真的被截断。
        assert!(rendered.ends_with('…'), "{rendered}");
    }

    #[test]
    fn truncation_counts_characters_not_bytes() {
        // 中文按字节算会被切坏，按字符算才是一个完整的省略。
        let text = "图".repeat(10);
        assert_eq!(truncate(&text, 10), text);
        assert_eq!(truncate(&text, 3), "图图图…");
        assert_eq!(truncate("short", DETAIL_LIMIT), "short");
    }
}

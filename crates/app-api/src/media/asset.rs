//! 媒体产物落在哪、怎么寻址、怎么判断它还算不算数（CAP-096「资产路径」）。
//!
//! # 三个决定
//!
//! 1. **路径只能从 [`world_store::WorldPaths`] 派生。** 世界目录的拼法在 `world-store` 的
//!    layout 里有一处单一入口（`database-ownership` 边界规则盯着它），所以这里从
//!    [`WorldPaths::artifacts`] 往下接一层 [`MEDIA_DIR`]，而不是自己拼
//!    `<data_dir>/worlds/<id>/...`。
//! 2. **文件名是请求的摘要，不是时间或序号。** 同一个请求永远落到同一个文件，重跑不会
//!    攒出一堆近似重复的副本，也不需要任何时候读一次时钟——本 crate 的
//!    `deterministic_scan` 会拒绝 app-api 里的墙钟调用，这个方案天生合规。
//! 3. **世界状态里不存 URL、不存字节、不存路径。** 世界状态只可能记住摘要（本来就只是
//!    字符串），产物本身在磁盘上，寻址靠 [`asset_url`] 这条纯函数。这样快照与金样不会
//!    因为「图生成过了」而漂移。
//!
//! # 陈旧怎么判断
//!
//! 有两件事都会被叫作「陈旧」，它们分开处理：
//!
//! - **内容变了**（文件被改、被截断、写到一半崩了）：侧车里记着 `content_digest` 和
//!   `bytes`，每次使用前重算一次，对不上就是 [`AssetState::Mismatched`]。
//! - **请求变了**（提示词、尺寸、音色改了）：请求摘要随之改变，于是指向的是**另一个文件**。
//!   旧文件不会被误用，因为它已经不在被寻址的名字上；它是孤儿，不是错误。
//!
//! 两者都不需要时间戳，因此也不会有「N 天前的资产过期」这种需要时钟的规则。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use model_client::media::{MediaAsset, MediaKind, MediaRequest};
use serde::{Deserialize, Serialize};
use world_domain::WorldId;
use world_store::WorldPaths;

use crate::catalog;
use crate::sha256_hex;

/// 世界目录下存放媒体产物的子目录名（`<world>/artifacts/media`）。
pub const MEDIA_DIR: &str = "media";

/// 资产 URL 的 scheme。
///
/// 用自定义 scheme 而不是 `file://`：URL 要能跨机器复现，所以它不能带绝对路径。
pub const ASSET_URL_SCHEME: &str = "worldmedia";

/// 请求摘要的前缀。方案一改就要换版本，否则新摘要会撞上旧文件名。
pub const REQUEST_DIGEST_DOMAIN: &str = "worldcreation-media-request/v1";

/// 侧车记录的格式版本。
pub const ASSET_RECORD_SCHEMA: u32 = 1;

/// 侧车记录的后缀。
pub const RECORD_SUFFIX: &str = ".json";

/// 一个世界放媒体产物的目录（`<world>/artifacts/media`）。
///
/// 它只是 [`WorldPaths`] 的一层派生，构造它不会创建任何目录；写文件时才建
/// （`world-store` 的 layout 文档写明「creating directories is the caller's job」）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaPaths {
    root: PathBuf,
}

impl MediaPaths {
    /// 从世界布局派生。
    #[must_use]
    pub fn for_world(paths: &WorldPaths) -> Self {
        Self {
            root: paths.artifacts().join(MEDIA_DIR),
        }
    }

    /// 从数据目录与世界 id 派生（内部走 [`crate::catalog`] 的单一拼路径入口）。
    #[must_use]
    pub fn under_data_dir(data_dir: &Path, world_id: WorldId) -> Self {
        Self::for_world(&catalog::world_paths(data_dir, world_id))
    }

    /// 媒体根目录。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 某个请求的产物文件：`<root>/<kind>/<请求摘要>.<后缀>`。
    #[must_use]
    pub fn file(&self, kind: MediaKind, request_digest: &str, extension: &str) -> PathBuf {
        self.root
            .join(kind.as_str())
            .join(format!("{request_digest}.{extension}"))
    }

    /// 某个请求的侧车记录：`<root>/<kind>/<请求摘要>.json`。
    #[must_use]
    pub fn record(&self, kind: MediaKind, request_digest: &str) -> PathBuf {
        self.root
            .join(kind.as_str())
            .join(format!("{request_digest}{RECORD_SUFFIX}"))
    }
}

/// 资产的稳定 URL：`worldmedia://<world_id>/<kind>/<请求摘要>.<后缀>`。
///
/// 它是 `(世界, 种类, 请求摘要, 后缀)` 的纯函数：同一份请求在任何机器、任何时间都得到
/// 同一个字符串，且不带任何绝对路径，所以可以安全地出现在 UI 与日志里。
#[must_use]
pub fn asset_url(
    world_id: WorldId,
    kind: MediaKind,
    request_digest: &str,
    extension: &str,
) -> String {
    format!(
        "{ASSET_URL_SCHEME}://{}/{}/{request_digest}.{extension}",
        world_id.to_hex(),
        kind.as_str()
    )
}

/// 请求的摘要，十六进制。
///
/// 摘要是「这个请求」的指纹，覆盖提示词与所有会影响产物的选项。字段用**长度前缀**编码
/// （`名字=字节数:内容`），所以「提示词里恰好写了一个像字段名的东西」不会被误当成字段。
#[must_use]
pub fn request_digest_hex(request: &MediaRequest) -> String {
    let mut preimage = String::from(REQUEST_DIGEST_DOMAIN);
    preimage.push('\n');
    push_field(&mut preimage, "kind", request.kind.as_str());
    push_field(&mut preimage, "prompt", &request.prompt);
    let image_size = request
        .image
        .as_ref()
        .and_then(|options| options.size.as_deref())
        .unwrap_or("");
    push_field(&mut preimage, "size", image_size);
    let image_model = request
        .image
        .as_ref()
        .and_then(|options| options.model.as_deref())
        .unwrap_or("");
    push_field(&mut preimage, "image_model", image_model);
    let speech_model = request
        .speech
        .as_ref()
        .and_then(|options| options.model.as_deref())
        .unwrap_or("");
    push_field(&mut preimage, "speech_model", speech_model);
    let speech = request.speech.as_ref();
    push_field(
        &mut preimage,
        "voice",
        speech
            .and_then(|options| options.voice.as_deref())
            .unwrap_or(""),
    );
    push_field(
        &mut preimage,
        "format",
        speech.map_or("", |options| options.format.as_str()),
    );
    let speed_milli = speech
        .and_then(|options| options.speed_milli)
        .map(|speed| speed.to_string())
        .unwrap_or_default();
    push_field(&mut preimage, "speed_milli", &speed_milli);
    sha256_hex(preimage.as_bytes())
}

/// 追加一个长度前缀字段。
fn push_field(preimage: &mut String, name: &str, value: &str) {
    preimage.push_str(name);
    preimage.push('=');
    preimage.push_str(&value.len().to_string());
    preimage.push(':');
    preimage.push_str(value);
    preimage.push('\n');
}

/// 侧车记录：一个产物文件的来源与校验和。
///
/// 它是 **Rust 侧**的记录，不直接进 JSON DTO；给 UI 的那份在 `job` 里，字节数按十进制
/// 字符串传（超过 2^53 的整数在 JS 里不精确）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRecord {
    /// 记录格式版本。
    pub schema: u32,
    /// `image` 或 `speech`。
    pub kind: String,
    /// 生成它的那个请求的摘要。
    pub request_digest: String,
    /// 产物字节自己的 sha256。
    pub content_digest: String,
    /// 认出来的媒体类型，例如 `image/png`。
    pub media_type: String,
    /// 文件后缀。
    pub extension: String,
    /// 字节数。
    pub bytes: u64,
    /// 对端自报的模型名（可能没有）。
    pub provider_model: Option<String>,
}

/// 一个刚写下去的产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredAsset {
    /// 生成它的请求摘要。
    pub request_digest: String,
    /// 产物字节的 sha256。
    pub content_digest: String,
    /// 稳定 URL。
    pub url: String,
    /// 磁盘上的绝对路径（给宿主打开文件用，不要进世界状态）。
    pub path: PathBuf,
    /// 字节数。
    pub bytes: u64,
    /// 媒体类型。
    pub media_type: String,
    /// 文件后缀。
    pub extension: String,
}

/// 一个产物现在是四种状态里的哪一种。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetState {
    /// 文件在、记录在、摘要对得上：可以放心用。
    Fresh(AssetRecord),
    /// 文件不在：还没生成过，或者被删了。
    Missing,
    /// 文件在，但字节与记录里的摘要/长度不符：被改过或没写完。
    Mismatched {
        /// 记录里写的摘要。
        recorded: String,
        /// 现在算出来的摘要。
        actual: String,
    },
    /// 记录缺失或读不动，没法判断这个文件是怎么来的。
    Unrecorded {
        /// 为什么读不出来。
        detail: String,
    },
}

impl AssetState {
    /// 能不能直接用。
    #[must_use]
    pub fn is_fresh(&self) -> bool {
        matches!(self, Self::Fresh(_))
    }
}

impl MediaPaths {
    /// 把一个产物写下去，并写它的侧车记录。
    ///
    /// 先写字节再写记录：中途崩了只会留下「有文件没记录」或「记录对不上文件」，两种都被
    /// [`Self::inspect`] 认成不可用，不会把半个文件当好图。
    ///
    /// # Errors
    ///
    /// 建目录、写文件、序列化记录失败时的 IO 错误。
    pub fn write(
        &self,
        world_id: WorldId,
        request: &MediaRequest,
        asset: &MediaAsset,
    ) -> io::Result<StoredAsset> {
        let request_digest = request_digest_hex(request);
        let content_digest = sha256_hex(&asset.bytes);
        let extension = asset.extension();
        let path = self.file(asset.kind, &request_digest, extension);

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, &asset.bytes)?;

        let record = AssetRecord {
            schema: ASSET_RECORD_SCHEMA,
            kind: asset.kind.as_str().to_string(),
            request_digest: request_digest.clone(),
            content_digest: content_digest.clone(),
            media_type: asset.media_type.to_string(),
            extension: extension.to_string(),
            bytes: u64::try_from(asset.bytes.len()).unwrap_or(u64::MAX),
            provider_model: asset.provider_model.clone(),
        };
        let line = serde_json::to_vec(&record).map_err(io::Error::other)?;
        fs::write(self.record(asset.kind, &request_digest), line)?;

        Ok(StoredAsset {
            url: asset_url(world_id, asset.kind, &request_digest, extension),
            request_digest,
            content_digest,
            path,
            bytes: record.bytes,
            media_type: record.media_type,
            extension: extension.to_string(),
        })
    }

    /// 看看某个请求的产物现在是什么状态。
    #[must_use]
    pub fn inspect(&self, kind: MediaKind, request_digest: &str) -> AssetState {
        let record_path = self.record(kind, request_digest);
        let Ok(text) = fs::read(&record_path) else {
            return AssetState::Missing;
        };
        let record: AssetRecord = match serde_json::from_slice(&text) {
            Ok(record) => record,
            Err(error) => {
                return AssetState::Unrecorded {
                    detail: format!("the sidecar record is not readable: {error}"),
                };
            }
        };

        let path = self.file(kind, request_digest, &record.extension);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return AssetState::Missing,
            Err(error) => {
                return AssetState::Unrecorded {
                    detail: format!("the asset file is not readable: {error}"),
                };
            }
        };

        let actual = sha256_hex(&bytes);
        if actual != record.content_digest || bytes.len() as u64 != record.bytes {
            return AssetState::Mismatched {
                recorded: record.content_digest.clone(),
                actual,
            };
        }
        if record.request_digest != request_digest {
            return AssetState::Unrecorded {
                detail: format!(
                    "the record names request {} but lives under {request_digest}",
                    record.request_digest
                ),
            };
        }
        AssetState::Fresh(record)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ASSET_URL_SCHEME, AssetState, MEDIA_DIR, MediaPaths, RECORD_SUFFIX, asset_url,
        request_digest_hex,
    };
    use crate::test_support::TempDataDir;
    use model_client::Latency;
    use model_client::media::{
        AudioFormat, ImageOptions, MediaAsset, MediaKind, MediaRequest, SpeechOptions,
    };
    use std::path::PathBuf;
    use world_domain::WorldId;
    use world_store::WorldPaths;

    fn world_id() -> WorldId {
        WorldId::from_hex("00112233445566778899aabbccddeeff").expect("a legal id")
    }

    fn other_world_id() -> WorldId {
        WorldId::from_hex("ffeeddccbbaa99887766554433221100").expect("a legal id")
    }

    fn paths_in(data_dir: &std::path::Path) -> MediaPaths {
        MediaPaths::under_data_dir(data_dir, world_id())
    }

    /// 一个带尺寸的图像请求（构造器只给默认值，尺寸要自己填）。
    fn image_with_size(prompt: &str, size: &str) -> MediaRequest {
        let mut request = MediaRequest::image("r", prompt);
        request.image = Some(ImageOptions {
            size: Some(size.to_string()),
            model: None,
        });
        request
    }

    fn speech_with(speed_milli: Option<u16>, format: AudioFormat) -> MediaRequest {
        let mut request = MediaRequest::speech("r", "hello");
        request.speech = Some(SpeechOptions {
            speed_milli,
            format,
            ..SpeechOptions::default()
        });
        request
    }

    fn png_asset(bytes: &[u8]) -> MediaAsset {
        MediaAsset {
            request_id: "req-1".to_string(),
            kind: MediaKind::Image,
            media_type: "image/png",
            bytes: bytes.to_vec(),
            provider_model: Some("image-model-1".to_string()),
            latency: Latency {
                enqueue_ms: 0,
                ttft_ms: 0,
                total_ms: 0,
            },
        }
    }

    #[test]
    fn assets_live_below_the_directory_the_layout_owns() {
        let data_dir = TempDataDir::new("media-layout");
        let paths = paths_in(data_dir.path());
        let expected = WorldPaths::under_data_dir(data_dir.path(), &world_id().to_hex())
            .artifacts()
            .join(MEDIA_DIR);
        assert_eq!(paths.root(), expected.as_path());
        assert!(paths.root().ends_with(MEDIA_DIR));
    }

    #[test]
    fn the_same_request_maps_to_the_same_file_and_the_same_digest() {
        let first = MediaRequest::image("r1", "一位站在雨里的剑客");
        let second = MediaRequest::image("r2", "一位站在雨里的剑客");
        assert_eq!(request_digest_hex(&first), request_digest_hex(&second));

        // 只换提示词、只换尺寸、只换种类、只换音色、只换语速，摘要都必须变。
        let changed = [
            MediaRequest::image("r", "一位站在雨里的剑客，侧脸"),
            image_with_size("一位站在雨里的剑客", "1792x1024"),
            MediaRequest::speech("r", "一位站在雨里的剑客"),
        ];
        for request in changed {
            assert_ne!(
                request_digest_hex(&request),
                request_digest_hex(&first),
                "{request:?} must not share a file with a different request"
            );
        }

        assert_ne!(
            request_digest_hex(&speech_with(Some(1_200), AudioFormat::Wav)),
            request_digest_hex(&MediaRequest::speech("r", "hello")),
            "speed and format change the bytes, so they must change the name"
        );
        assert_ne!(
            request_digest_hex(&speech_with(Some(1_200), AudioFormat::Mp3)),
            request_digest_hex(&speech_with(Some(1_000), AudioFormat::Mp3)),
            "two speeds are two different recordings"
        );
    }

    #[test]
    fn a_prompt_that_looks_like_a_field_cannot_forge_one() {
        // 如果摘要只是把字段串起来，这两条会撞在一起：第二条的提示词里写了一个
        // 看起来像 `size=9:1792x1024` 的片段。长度前缀让它们必然不同。
        let honest = image_with_size("雨", "1792x1024");
        let forged = MediaRequest::image("r", "雨\nsize=9:1792x1024");
        assert_ne!(request_digest_hex(&honest), request_digest_hex(&forged));
    }

    #[test]
    fn the_url_carries_the_world_and_the_digest_and_no_absolute_path() {
        let digest = request_digest_hex(&MediaRequest::image("r", "雨"));
        let url = asset_url(world_id(), MediaKind::Image, &digest, "png");
        assert!(url.starts_with(&format!("{ASSET_URL_SCHEME}://")));
        assert!(url.contains(&world_id().to_hex()));
        assert!(url.contains(MediaKind::Image.as_str()));
        assert!(url.ends_with(&format!("{digest}.png")));
        // 同一组输入永远是同一个 URL：它不含时间、序号、数据目录。
        assert_eq!(url, asset_url(world_id(), MediaKind::Image, &digest, "png"));
        assert_ne!(
            url,
            asset_url(other_world_id(), MediaKind::Image, &digest, "png"),
            "两个世界的同一份请求不能共用一个 URL"
        );
        // URL 必须能在别的机器上复现，所以它不能带盘符或反斜杠路径。
        assert!(
            !url.contains('\\'),
            "a url must not smuggle in a path: {url}"
        );
        assert!(
            url.matches('/').count() == 4,
            "worldmedia://world/kind/name.ext has exactly four slashes: {url}"
        );
    }

    #[test]
    fn writing_the_same_asset_twice_produces_byte_identical_files() {
        let data_dir = TempDataDir::new("media-idempotent");
        let paths = paths_in(data_dir.path());
        let request = MediaRequest::image("r1", "雨中的剑客");
        let asset = png_asset(b"\x89PNG\r\n\x1a\n\x00payload");

        let first = paths
            .write(world_id(), &request, &asset)
            .expect("the first write");
        let first_bytes = std::fs::read(&first.path).expect("read back");
        let first_record =
            std::fs::read(paths.record(MediaKind::Image, &first.request_digest)).expect("record");

        let second = paths
            .write(world_id(), &request, &asset)
            .expect("the second write");
        let second_bytes = std::fs::read(&second.path).expect("read back again");
        let second_record =
            std::fs::read(paths.record(MediaKind::Image, &second.request_digest)).expect("record");

        assert_eq!(first.path, second.path, "same request, same file");
        assert_eq!(first_bytes, second_bytes);
        assert_eq!(
            first_record, second_record,
            "the sidecar must not record a timestamp or anything else that drifts"
        );
        assert!(
            paths
                .inspect(MediaKind::Image, &first.request_digest)
                .is_fresh()
        );
    }

    #[test]
    fn a_new_prompt_is_a_new_file_and_leaves_the_old_one_alone() {
        let data_dir = TempDataDir::new("media-new-prompt");
        let paths = paths_in(data_dir.path());
        let asset = png_asset(b"\x89PNG\r\n\x1a\n\x00payload");
        let first = paths
            .write(world_id(), &MediaRequest::image("r1", "雨"), &asset)
            .expect("write the first");
        let second = paths
            .write(world_id(), &MediaRequest::image("r2", "雪"), &asset)
            .expect("write the second");

        assert_ne!(first.path, second.path);
        assert!(
            first.path.exists(),
            "the old asset is an orphan, not a casualty"
        );
        assert!(second.path.exists());
        // 两个请求各自新鲜，谁也代表不了谁。
        assert!(
            paths
                .inspect(MediaKind::Image, &first.request_digest)
                .is_fresh()
        );
        assert!(
            paths
                .inspect(MediaKind::Image, &second.request_digest)
                .is_fresh()
        );
    }

    #[test]
    fn an_untouched_request_is_missing_not_fresh() {
        let data_dir = TempDataDir::new("media-missing");
        let paths = paths_in(data_dir.path());
        let digest = request_digest_hex(&MediaRequest::image("r", "还没有生成过"));
        assert_eq!(
            paths.inspect(MediaKind::Image, &digest),
            AssetState::Missing
        );
    }

    #[test]
    fn a_tampered_file_is_mismatched_rather_than_fresh() {
        let data_dir = TempDataDir::new("media-tampered");
        let paths = paths_in(data_dir.path());
        let stored = paths
            .write(
                world_id(),
                &MediaRequest::image("r", "雨"),
                &png_asset(b"\x89PNG\r\n\x1a\n\x00payload"),
            )
            .expect("write");
        assert!(
            paths
                .inspect(MediaKind::Image, &stored.request_digest)
                .is_fresh()
        );

        // 改一个字节：还是那个文件，已经不是那张图。
        std::fs::write(&stored.path, b"\x89PNG\r\n\x1a\n\x00payloaX").expect("overwrite");
        match paths.inspect(MediaKind::Image, &stored.request_digest) {
            AssetState::Mismatched { recorded, actual } => {
                assert_eq!(recorded, stored.content_digest);
                assert_ne!(actual, recorded);
            }
            other => panic!("a tampered asset must not read as {other:?}"),
        }
    }

    #[test]
    fn a_file_without_a_record_is_not_trusted() {
        let data_dir = TempDataDir::new("media-unrecorded");
        let paths = paths_in(data_dir.path());
        let stored = paths
            .write(
                world_id(),
                &MediaRequest::image("r", "雨"),
                &png_asset(b"\x89PNG\r\n\x1a\n\x00payload"),
            )
            .expect("write");

        // 记录没了：文件还在，但没人能说清它是按哪个请求、什么类型写下来的。
        std::fs::remove_file(paths.record(MediaKind::Image, &stored.request_digest))
            .expect("drop the record");
        assert_eq!(
            paths.inspect(MediaKind::Image, &stored.request_digest),
            AssetState::Missing,
            "without a record the asset is simply not there as far as addressing goes"
        );
    }

    #[test]
    fn the_file_and_the_record_keep_the_shape_the_url_promises() {
        let data_dir = TempDataDir::new("media-shape");
        let paths = paths_in(data_dir.path());
        let stored = paths
            .write(
                world_id(),
                &MediaRequest::speech("r", "你好"),
                &MediaAsset {
                    request_id: "r".to_string(),
                    kind: MediaKind::Speech,
                    media_type: "audio/mpeg",
                    bytes: b"ID3\x00audio".to_vec(),
                    provider_model: None,
                    latency: model_client::types::Latency {
                        enqueue_ms: 0,
                        ttft_ms: 0,
                        total_ms: 0,
                    },
                },
            )
            .expect("write");

        let expected: PathBuf = paths
            .root()
            .join("speech")
            .join(format!("{}.mp3", stored.request_digest));
        assert_eq!(stored.path, expected);
        assert!(
            stored
                .url
                .ends_with(&format!("{}.mp3", stored.request_digest))
        );
        assert_eq!(stored.extension, "mp3");
        assert_eq!(stored.bytes, 9);
        assert!(
            paths
                .root()
                .join("speech")
                .join(format!("{}{RECORD_SUFFIX}", stored.request_digest))
                .exists()
        );
    }
}

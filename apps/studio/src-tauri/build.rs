//! Tauri 构建脚本。
//!
//! Resolves tauri.conf.json, embeds the front-end assets (`frontendDist`) for
//! non-dev builds, generates capability schemas into ./gen/schemas, and embeds
//! the Windows icon/manifest resources.
//!
//! `tauri_build::build()` panics on a configuration error, which fails the build
//! 而不是产出一个只会在启动时失败的二进制。
//!
//! # Reproducible image (JOB-0049)
//!
//! `link.exe` 默认把当前时钟写进 COFF 的 `TimeDateStamp`。
//! 这个戳随后被复制进每个 `IMAGE_DEBUG_DIRECTORY` 条目，而
//! CodeView 的 `RSDS` GUID 又是包含它的内容哈希——于是一次读时钟
//! 就让同一份源码的两次构建之间有二十字节的镜像差异，
//! 而 NSIS 压缩器会把这二十字节变成约 1.2 kB 的安装包
//! difference.
//!
//! `/Brepro` replaces the clock with a hash of the linker's own inputs. The effect
//! is measured, not assumed: `tests/packaging/reproducible-build.ps1` builds the
//! 同一棵源码树两次，并要求两个宿主可执行文件与两个安装包
//! 逐字节相同，而它的变异分支会删掉这个开关，以证明这道门禁会
//! 变红。
//!
//! 只在 MSVC 环境下传它。其它工具链不认识
//! 这个开关，而这一行绝不能成为非 Windows 构建失败的理由。

fn main() {
    tauri_build::build();

    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if env == "msvc" {
        println!("cargo:rustc-link-arg=/Brepro");
    }
}

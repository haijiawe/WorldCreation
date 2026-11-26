//! Tauri build script.
//!
//! Resolves tauri.conf.json, embeds the front-end assets (`frontendDist`) for
//! non-dev builds, generates capability schemas into ./gen/schemas, and embeds
//! the Windows icon/manifest resources.
//!
//! `tauri_build::build()` panics on a configuration error, which fails the build
//! instead of producing a binary that would only fail at startup.
//!
//! # Reproducible image (JOB-0049)
//!
//! `link.exe` stamps the current clock into the COFF `TimeDateStamp` by default.
//! That stamp is then copied into every `IMAGE_DEBUG_DIRECTORY` entry, and the
//! CodeView `RSDS` GUID is a hash of content that includes it — so one clock read
//! makes twenty bytes of the image differ between two builds of identical sources,
//! and the NSIS compressor turns those twenty bytes into about 1.2 kB of installer
//! difference.
//!
//! `/Brepro` replaces the clock with a hash of the linker's own inputs. The effect
//! is measured, not assumed: `tests/packaging/reproducible-build.ps1` builds the
//! same tree twice and requires the two host executables and the two installers to
//! be byte-identical, and its mutation leg removes this flag to prove the gate can
//! go red.
//!
//! It is passed only for the MSVC environment. Other toolchains do not understand
//! the switch, and this line must never be the reason a non-Windows build fails.

fn main() {
    tauri_build::build();

    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if env == "msvc" {
        println!("cargo:rustc-link-arg=/Brepro");
    }
}

//! The stdout wire: one compact JSON object per line, results only.
//!
//! Contract §5.4 rule 1 makes stdout a machine channel. Two consequences shape this
//! module: every value is serialised compactly (no pretty printer, no blank lines), and
//! every `u64` that crosses the wire is written as a **decimal string**, matching the
//! §5.3 object-model rule that `app-api` already follows for `tick`/`revision`/`sequence`
//! (`serde_json` would otherwise emit a JSON number, which a JavaScript consumer silently
//! rounds above 2^53).

use std::io::Write;

use serde_json::Value;

use crate::error::ToolError;

/// Encodes a 32-byte digest as lowercase hex, the form the golden file and every
/// `output_blake3`/`state_hash` field use.
#[must_use]
pub fn hex32(bytes: &[u8; 32]) -> String {
    blake3::Hash::from(*bytes).to_hex().to_string()
}

/// Writes one compact JSON object followed by a newline to stdout.
///
/// # Errors
///
/// [`ToolError`] when stdout is closed (a caller that stopped reading, e.g. `| head`).
pub fn emit(value: &Value) -> Result<(), ToolError> {
    let text = value.to_string();
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    writeln!(lock, "{text}")
        .and_then(|()| lock.flush())
        .map_err(|error| ToolError::io("could not write a result to stdout", &error))
}

/// Writes one diagnostic line to stderr.
///
/// Diagnostics never go to stdout, so a `jq` consumer of stdout is unaffected.
pub fn note(message: impl std::fmt::Display) {
    eprintln!("worldctl: {message}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_is_lowercase_hex_of_32_bytes() {
        assert_eq!(
            hex32(&[0u8; 32]),
            "0000000000000000000000000000000000000000000000000000000000000000"
        );
        assert_eq!(hex32(&[0xff; 32]), "f".repeat(64));
        assert_eq!(hex32(&[0x0au8; 32]).len(), 64);
    }
}

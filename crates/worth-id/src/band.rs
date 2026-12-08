//! Compile-time package bands for macro expansion fences.

/// Whether `package` starts with one of `prefixes` (empty prefixes never match).
pub const fn package_in_band(package: &str, prefixes: &[&str]) -> bool {
    let mut index = 0;
    while index < prefixes.len() {
        if starts_with(package.as_bytes(), prefixes[index].as_bytes()) {
            return true;
        }
        index += 1;
    }
    false
}

const fn starts_with(package: &[u8], prefix: &[u8]) -> bool {
    if prefix.is_empty() || prefix.len() > package.len() {
        return false;
    }
    let mut index = 0;
    while index < prefix.len() {
        if package[index] != prefix[index] {
            return false;
        }
        index += 1;
    }
    true
}

/// Rejects compilation unless the expanding Cargo package is in one of the
/// given bands. Evaluated in a `const`, so it leaves no runtime trace.
///
/// ```
/// worth_id::band_guard!("worth-");
/// ```
///
/// ```compile_fail
/// worth_id::band_guard!("vendor-");
/// ```
#[macro_export]
macro_rules! band_guard {
    ($first:literal $(, $rest:literal)* $(,)?) => {
        const _: () = assert!(
            $crate::package_in_band(env!("CARGO_PKG_NAME"), &[$first $(, $rest)*]),
            concat!("package `", env!("CARGO_PKG_NAME"), "` is outside the bands ", $first $(, ", ", $rest)*),
        );
    };
}

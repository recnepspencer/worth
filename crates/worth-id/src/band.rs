//! Compile-time package bands for macro expansion fences.

/// Whether `package` starts with one of `prefixes` (empty prefixes never match).
pub const fn package_in_band(package: &str, prefixes: &[&str]) -> bool {
    let mut remaining = prefixes;
    while let [prefix, rest @ ..] = remaining {
        if starts_with(package.as_bytes(), prefix.as_bytes()) {
            return true;
        }
        remaining = rest;
    }
    false
}

const fn starts_with(package: &[u8], prefix: &[u8]) -> bool {
    if prefix.is_empty() {
        return false;
    }
    let (mut package, mut prefix) = (package, prefix);
    loop {
        match (prefix, package) {
            ([], _) => return true,
            (_, []) => return false,
            ([expected, prefix_rest @ ..], [found, package_rest @ ..]) => {
                if *expected != *found {
                    return false;
                }
                prefix = prefix_rest;
                package = package_rest;
            }
        }
    }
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

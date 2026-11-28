//! Unit-only layout evidence; constructs no runtime, proof or authority.
use super::*;

pub(crate) fn collect(census: &mut crate::inline_type_sizes::Census) {
    {
        census.owner::<SignalRuntimeAccessError>(
            "crates/worth-runtime-bridge/src/signal_runtime.rs",
            "SignalRuntimeAccessError",
            128 * 1024,
        );
    }
}

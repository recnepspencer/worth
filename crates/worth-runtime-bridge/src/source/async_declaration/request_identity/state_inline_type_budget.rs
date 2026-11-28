//! Unit-only layout evidence; constructs no runtime, proof or authority.
use super::*;

pub(crate) fn collect(census: &mut crate::inline_type_sizes::Census) {
    {
        let mut owner = census.owner::<SignalRuntimeThreadAffinityError>(
            "crates/worth-runtime-bridge/src/signal_runtime.rs",
            "SignalRuntimeThreadAffinityError",
            128 * 1024,
        );
        owner.field::<u64>("runtime_key");
        owner.field::<ThreadId>("owner");
        owner.field::<ThreadId>("current");
    }
}

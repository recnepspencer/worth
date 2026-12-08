//! Temporary lowering storage owned by one installed attempt provider.
use std::sync::Mutex;

use super::effect_lowering::WorthQueryLoweredProviderEffect;

const RETAIN_CEILING: usize = 128 * 1024;

/// Holds one vacant buffer. Concurrent attempts can each proceed with private
/// storage and the checkout never holds the lock while lowering effects.
#[derive(Default)]
pub(crate) struct AttemptScratchArena {
    idle: Mutex<Vec<WorthQueryLoweredProviderEffect>>,
}

impl AttemptScratchArena {
    pub(super) fn checkout(&self) -> AttemptScratch<'_> {
        let mut idle = self
            .idle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        AttemptScratch {
            arena: Some(self),
            effects: std::mem::take(&mut *idle),
        }
    }
}

#[derive(Default)]
pub(super) struct AttemptScratch<'arena> {
    arena: Option<&'arena AttemptScratchArena>,
    pub(super) effects: Vec<WorthQueryLoweredProviderEffect>,
}

impl Drop for AttemptScratch<'_> {
    fn drop(&mut self) {
        let Some(arena) = self.arena else { return };
        self.effects.clear();
        let retained_bytes =
            self.effects.capacity() * std::mem::size_of::<WorthQueryLoweredProviderEffect>();
        if retained_bytes <= RETAIN_CEILING {
            let mut idle = arena
                .idle
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if idle.capacity() < self.effects.capacity() {
                std::mem::swap(&mut *idle, &mut self.effects);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationEmission;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    worth_query_declaration::worth_query_structured_value_binding!(PayloadBinding for u64 {
        identity: "query.attempt-scratch.payload.v1"
    });

    fn effect() -> WorthQueryLoweredProviderEffect {
        WorthQueryLoweredProviderEffect::Emission(WorthQueryApplicationEmission::new::<
            PayloadBinding,
        >("buffered", 42))
    }

    #[test]
    fn refused_and_unwound_lowering_return_the_buffer_empty() {
        let arena = AttemptScratchArena::default();
        let refuse = || {
            let mut scratch = arena.checkout();
            scratch.effects.push(effect());
            Err::<(), _>("refused")
        };
        assert_eq!(refuse(), Err("refused"));
        assert!(catch_unwind(AssertUnwindSafe(|| {
            let mut scratch = arena.checkout();
            assert!(scratch.effects.is_empty());
            assert!(scratch.effects.capacity() > 0);
            scratch.effects.push(effect());
            panic!("interrupted lowering");
        }))
        .is_err());
        let next = arena.checkout();
        assert!(next.effects.is_empty());
        assert!(next.effects.capacity() > 0);
    }

    #[test]
    fn dropping_oversize_scratch_retains_no_oversize_buffer() {
        let arena = AttemptScratchArena::default();
        let mut scratch = arena.checkout();
        scratch.effects.reserve_exact(
            RETAIN_CEILING / std::mem::size_of::<WorthQueryLoweredProviderEffect>() + 1,
        );
        drop(scratch);
        assert_eq!(arena.checkout().effects.capacity(), 0);
    }
}

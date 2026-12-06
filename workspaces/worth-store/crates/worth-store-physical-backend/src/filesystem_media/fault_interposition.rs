//! Certification fault and pause injection at the real media boundary.
//!
//! Only unit tests and `certification-test-authority` builds can construct a
//! fault rule, so every other build compiles the interposer and its per-attempt
//! state to zero-sized no-ops: no lock, no rule scan, no identity binding.
#[cfg(any(test, feature = "certification-test-authority"))]
pub(super) use armed::{MediaFaultAttempt, MediaFaultInterposer};
#[cfg(not(any(test, feature = "certification-test-authority")))]
pub(super) use inert::{MediaFaultAttempt, MediaFaultInterposer};

#[cfg(any(test, feature = "certification-test-authority"))]
mod armed {
    use std::sync::{Mutex, OnceLock};

    use super::super::{
        fault_schedule::{MediaFaultDirective, MediaFaultSchedule},
        operation_counters::MediaCounterCells,
        MediaCounterTerminal, MediaOperationRole,
    };

    #[derive(Debug)]
    pub(in crate::filesystem_media) struct MediaFaultInterposer {
        schedule: MediaFaultSchedule,
        role_ordinals: Mutex<[u64; MediaOperationRole::ALL.len()]>,
        identified_role_ordinals: Mutex<[u64; MediaOperationRole::ALL.len()]>,
        owner: OnceLock<super::super::MediaOwnerIdentity>,
        runtime_incarnation: OnceLock<u64>,
        store: OnceLock<worth_store_physical_format::store_namespace::StableStoreIdentity>,
    }

    impl MediaFaultInterposer {
        pub(in crate::filesystem_media) fn new(schedule: MediaFaultSchedule) -> Self {
            Self {
                schedule,
                role_ordinals: Mutex::new([0; MediaOperationRole::ALL.len()]),
                identified_role_ordinals: Mutex::new([0; MediaOperationRole::ALL.len()]),
                owner: OnceLock::new(),
                runtime_incarnation: OnceLock::new(),
                store: OnceLock::new(),
            }
        }

        pub(in crate::filesystem_media) fn schedules_faults(&self) -> bool {
            !self.schedule.rules.is_empty()
        }

        pub(in crate::filesystem_media) fn attempt(
            &self,
            role: MediaOperationRole,
            requested_bytes: u64,
            coordinates: super::super::MediaOperationCoordinates,
            counters: &MediaCounterCells,
        ) -> MediaFaultAttempt {
            let ordinal = next_ordinal(&self.role_ordinals, role);
            let identified_ordinal = coordinates
                .operation_identity()
                .map(|_| next_ordinal(&self.identified_role_ordinals, role));
            let context = super::super::MediaOperationContext::new(
                super::super::MediaOperationIdentityBinding {
                    owner: self.owner.get().copied(),
                    runtime_incarnation: self.runtime_incarnation.get().copied(),
                    store: self.store.get().copied(),
                },
                role,
                requested_bytes,
                coordinates,
                ordinal,
                identified_ordinal,
            );
            let directive = self
                .schedule
                .rules
                .iter()
                .find(|rule| rule.matches(context))
                .map(|rule| rule.directive.clone());
            if directive.is_some() {
                counters.record_fault_match(context);
            }
            if let Some(
                MediaFaultDirective::PauseBefore(gate)
                | MediaFaultDirective::PauseBeforeThenFailBefore { gate, .. },
            ) = &directive
            {
                gate.pause(Some(context));
            }
            MediaFaultAttempt { context, directive }
        }

        pub(in crate::filesystem_media) fn bind_runtime_incarnation(&self, runtime: u64) {
            let _ = self.runtime_incarnation.set(runtime);
        }

        pub(in crate::filesystem_media) fn bind_owner(
            &self,
            owner: super::super::MediaOwnerIdentity,
        ) {
            let _ = self.owner.set(owner);
        }

        pub(in crate::filesystem_media) fn bind_store(
            &self,
            store: worth_store_physical_format::store_namespace::StableStoreIdentity,
        ) {
            let _ = self.store.set(store);
        }

        pub(in crate::filesystem_media) fn pause_before_lease_release(
            &self,
            attempt: &MediaFaultAttempt,
        ) {
            if let Some(gate) = &self.schedule.lease_release_pause {
                gate.pause(Some(attempt.context));
            }
        }
    }

    fn next_ordinal(
        ordinals: &Mutex<[u64; MediaOperationRole::ALL.len()]>,
        role: MediaOperationRole,
    ) -> u64 {
        let mut ordinals = ordinals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let slot = &mut ordinals[role.index()];
        *slot = slot.saturating_add(1);
        *slot
    }

    pub(in crate::filesystem_media) struct MediaFaultAttempt {
        context: super::super::MediaOperationContext,
        directive: Option<MediaFaultDirective>,
    }

    impl MediaFaultAttempt {
        pub(in crate::filesystem_media) fn fail_before_error(&self) -> Option<std::io::Error> {
            match &self.directive {
                Some(
                    MediaFaultDirective::FailBefore { kind, raw_os_error }
                    | MediaFaultDirective::PauseBeforeThenFailBefore {
                        kind, raw_os_error, ..
                    },
                ) => Some(injected_error(*kind, *raw_os_error)),
                _ => None,
            }
        }

        pub(in crate::filesystem_media) fn barrier_error(&self) -> Option<std::io::Error> {
            match &self.directive {
                Some(MediaFaultDirective::FailBarrier { kind, raw_os_error }) => {
                    Some(injected_error(*kind, *raw_os_error))
                }
                _ => None,
            }
        }

        pub(in crate::filesystem_media) fn transfer_limit(&self, requested: u64) -> u64 {
            match &self.directive {
                Some(
                    MediaFaultDirective::AllowPrefix { bytes }
                    | MediaFaultDirective::AllowPrefixThenPause { bytes, .. },
                ) => requested.min(*bytes),
                _ => requested,
            }
        }

        pub(in crate::filesystem_media) fn effect_observation_is_indeterminate(&self) -> bool {
            matches!(
                self.directive,
                Some(MediaFaultDirective::IndeterminateAfterEffect)
                    | Some(MediaFaultDirective::InterruptReplacementObservation)
            )
        }

        pub(in crate::filesystem_media) fn after_boundary(&self) {
            assert!(
                !matches!(self.directive, Some(MediaFaultDirective::PanicAfter)),
                "certification panic after completed media effect"
            );
            if let Some(
                MediaFaultDirective::PauseAfter(gate)
                | MediaFaultDirective::AllowPrefixThenPause { gate, .. },
            ) = &self.directive
            {
                gate.pause(Some(self.context));
            }
        }

        pub(in crate::filesystem_media) fn record_terminal(
            &self,
            counters: &MediaCounterCells,
            terminal: MediaCounterTerminal,
            completed_bytes: u64,
        ) {
            if self.directive.is_some() {
                counters.record_fault_terminal(self.context, terminal, completed_bytes);
            }
        }
    }

    fn injected_error(kind: std::io::ErrorKind, raw_os_error: Option<i32>) -> std::io::Error {
        raw_os_error
            .map(std::io::Error::from_raw_os_error)
            .unwrap_or_else(|| std::io::Error::from(kind))
    }
}

#[cfg(not(any(test, feature = "certification-test-authority")))]
mod inert {
    use super::super::{
        fault_schedule::MediaFaultSchedule, operation_counters::MediaCounterCells,
        MediaCounterTerminal, MediaOperationRole,
    };

    /// An ordinary build cannot construct a fault rule, so it has nothing to
    /// interpose: the schedule it is handed is always empty.
    #[derive(Debug)]
    pub(in crate::filesystem_media) struct MediaFaultInterposer;

    impl MediaFaultInterposer {
        #[inline(always)]
        pub(in crate::filesystem_media) fn new(_schedule: MediaFaultSchedule) -> Self {
            Self
        }

        #[inline(always)]
        pub(in crate::filesystem_media) fn schedules_faults(&self) -> bool {
            false
        }

        #[inline(always)]
        pub(in crate::filesystem_media) fn attempt(
            &self,
            _role: MediaOperationRole,
            _requested_bytes: u64,
            _coordinates: super::super::MediaOperationCoordinates,
            _counters: &MediaCounterCells,
        ) -> MediaFaultAttempt {
            MediaFaultAttempt
        }

        #[inline(always)]
        pub(in crate::filesystem_media) fn bind_runtime_incarnation(&self, _runtime: u64) {}

        #[inline(always)]
        pub(in crate::filesystem_media) fn bind_owner(
            &self,
            _owner: super::super::MediaOwnerIdentity,
        ) {
        }

        #[inline(always)]
        pub(in crate::filesystem_media) fn bind_store(
            &self,
            _store: worth_store_physical_format::store_namespace::StableStoreIdentity,
        ) {
        }

        #[inline(always)]
        pub(in crate::filesystem_media) fn pause_before_lease_release(
            &self,
            _attempt: &MediaFaultAttempt,
        ) {
        }
    }

    pub(in crate::filesystem_media) struct MediaFaultAttempt;

    impl MediaFaultAttempt {
        #[inline(always)]
        pub(in crate::filesystem_media) fn fail_before_error(&self) -> Option<std::io::Error> {
            None
        }

        #[inline(always)]
        pub(in crate::filesystem_media) fn barrier_error(&self) -> Option<std::io::Error> {
            None
        }

        #[inline(always)]
        pub(in crate::filesystem_media) fn transfer_limit(&self, requested: u64) -> u64 {
            requested
        }

        #[inline(always)]
        pub(in crate::filesystem_media) fn effect_observation_is_indeterminate(&self) -> bool {
            false
        }

        #[inline(always)]
        pub(in crate::filesystem_media) fn after_boundary(&self) {}

        #[inline(always)]
        pub(in crate::filesystem_media) fn record_terminal(
            &self,
            _counters: &MediaCounterCells,
            _terminal: MediaCounterTerminal,
            _completed_bytes: u64,
        ) {
        }
    }

    /// Ordinary and release builds carry no fault-injection state at all.
    const _: () = assert!(std::mem::size_of::<MediaFaultInterposer>() == 0);
    const _: () = assert!(std::mem::size_of::<MediaFaultAttempt>() == 0);
}

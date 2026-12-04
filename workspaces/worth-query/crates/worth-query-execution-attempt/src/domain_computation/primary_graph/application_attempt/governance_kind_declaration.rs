//! Declares each kind's binding and closed commit policy in one place.
macro_rules! governance_kind {
    (
        $(#[$docs:meta])* $kind:ident => $program:ident,
        binding: $binding:ty => $take:ident,
        target: $target:ident,
        required: $required:ident,
        mismatch: $mismatch:ident,
        direct_denial: $direct:ident,
        currentness: $currentness:ident,
        effects: $effects:ident,
        outcome: $outcome:ident $(=> $settle:ident)?,
        $(replay: $has:ident => $restore:ident : $predecessor:ty,)?
        $(materialize: $materialize:ident,)?
    ) => {
        $(#[$docs])*
        pub struct $kind;

        /// The exact effect program and its move-only lifecycle binding.
        pub type $program<S, O, I, E> =
            super::governance_materialization::GovernanceLifecycleProgram<$kind, S, O, I, E>;

        impl super::governance_materialization::sealed::Sealed for $kind {}

        impl super::governance_materialization::GovernanceLifecycleKind for $kind {
            type Binding = $binding;
            type Outcome = $outcome;
            type Target<'a, S: 'a, E: 'a> = super::governance_kind_declaration::governance_kind!(@target $target, 'a, S, E);
            const REQUIRED: WorthQueryApplicationAttemptDenialKind =
                WorthQueryApplicationAttemptDenialKind::$required;
            const MISMATCH: WorthQueryApplicationAttemptDenialKind =
                WorthQueryApplicationAttemptDenialKind::$mismatch;
            const DIRECT_DENIAL: super::governance_materialization::DirectDenial =
                super::governance_materialization::DirectDenial::$direct;

            fn take_binding<S, O, I, E>(
                admission: &mut WorthQueryAdmittedApplicationOperation<S, O, I, E>,
            ) -> Option<Self::Binding> {
                admission.$take()
            }

            fn expected_effects<'binding, 'a, S: 'a, O, I, E, Entity: 'a>(
                binding: &'binding Self::Binding,
                read_set: &GovernanceReadSet<S, O, I, E>,
                target: Self::Target<'a, S, Entity>,
            ) -> Result<GovernanceEffects<'binding>, WorthQueryApplicationAttemptDenial> {
                $effects(binding, read_set, target)
            }

            fn currentness(binding: &Self::Binding) -> WorthQueryElevationCommitCurrentness {
                super::governance_kind_declaration::governance_kind!(@currentness $currentness, binding)
            }

            super::governance_kind_declaration::governance_kind!(@outcome $outcome $(=> $settle)?);
            super::governance_kind_declaration::governance_kind!(@replay $($has => $restore : $predecessor)?);
        }
        $(
            impl<S, O, I, E> GovernanceReadSet<S, O, I, E> {
                pub fn $materialize(self) -> Result<$program<S, O, I, E>, WorthQueryApplicationAttemptDenial> {
                    self.materialize_governance::<$kind, ()>(())
                }
            }
        )?
    };
    (@target Unit, $a:lifetime, $s:ident, $e:ident) => { () };
    (@target Entity, $a:lifetime, $s:ident, $e:ident) => {
        &$a WorthQueryApplicationEntityIdentity<$s, $e>
    };
    (@currentness None, $binding:ident) => {{
        let _ = $binding;
        WorthQueryElevationCommitCurrentness::None
    }};
    (@currentness $method:ident, $binding:ident) => {
        WorthQueryElevationCommitCurrentness::$method($binding)
    };
    (@outcome $outcome:ident => $settle:ident) => {
        fn outcome(outcome: WorthQueryApplicationCommitOutcome, binding: Self::Binding) -> Self::Outcome {
            $settle(outcome, binding)
        }

        fn advancement_result_lost(_outcome: WorthQueryApplicationCommitOutcome) -> Self::Outcome {
            $outcome::Indeterminate
        }
    };
    (@outcome $outcome:ident) => {
        fn outcome(outcome: WorthQueryApplicationCommitOutcome, _binding: Self::Binding) -> Self::Outcome {
            outcome
        }

        fn advancement_result_lost(outcome: WorthQueryApplicationCommitOutcome) -> Self::Outcome {
            outcome
        }
    };
    (@replay $has:ident => $restore:ident : $predecessor:ty) => {
        type Predecessor = $predecessor;

        fn has_replay_binding<S, O, I, E>(
            admission: &WorthQueryAdmittedApplicationOperation<S, O, I, E>,
        ) -> bool {
            admission.$has().is_some()
        }

        fn replay_predecessor(binding: Self::Binding) -> Self::Predecessor {
            binding.$restore()
        }
    };
    (@replay) => {
        type Predecessor = ();

        fn has_replay_binding<S, O, I, E>(
            _admission: &WorthQueryAdmittedApplicationOperation<S, O, I, E>,
        ) -> bool {
            false
        }

        fn replay_predecessor(_binding: Self::Binding) -> Self::Predecessor {}
    };
}

pub(super) use governance_kind;

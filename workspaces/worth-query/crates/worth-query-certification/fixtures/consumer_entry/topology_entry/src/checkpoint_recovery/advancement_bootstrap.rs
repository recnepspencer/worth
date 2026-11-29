//! The real installation owns preparation, seed delivery and publication together.
use super::*;
use worth_query_host::facade::{
    application_contribution::WorthQueryManagedComputationResourceDenial as Resource,
    primary_graph::{
        advancement_requests_on_this_thread_for_test as reports,
        installed_source_reads_on_this_thread_for_test as reads,
    },
};

#[cfg(test)]
mod serial {
    use super::*;
    #[test]
    fn bootstrap_opens_once_before_its_registry_reader_and_seeding() {
        let _guard = checkpoint_recovery_test_guard();
        reports();
        let before = reads();
        let application = support::try_install_in_memory_program_with_limits::<CheckpointProgram>(
            Default::default(),
            support::limits(support::DEFAULT_RETAINED_COMMITS, support::invalidation()),
            support::seed_cycle,
        )
        .unwrap();
        assert!(
            reads() > before,
            "the admitted installation entered the real reader"
        );
        assert_eq!(
            reports().len(),
            1,
            "preparation, seeding and publication borrow one root"
        );
        drop(application);

        // Fresh Directory Home open and reopen also enter the real source reader.
        let dir_app = support::open_directory(None);
        let directory = dir_app.checkpoint_and_close_for_reopen();
        let before = reads();
        let reopened = support::open_directory(Some(directory));
        assert!(
            reads() > before,
            "directory Home reopen enters the same source reader"
        );
        drop(reopened);

        for zero_memory in [false, true] {
            let policy = worth_foundational::ExecutionRequestPolicy::new(
                worth_foundational::ExecutionPosture::Serial,
                worth_foundational::DeterminismContract::CanonicalBitwise,
                worth_foundational::ExecutionBudget::new(
                    NonZeroUsize::MIN,
                    if zero_memory { Some(0) } else { None },
                    Some(if zero_memory { 8_000_000 } else { 0 }),
                ),
            );
            let limits =
                support::limits_with_policy(32, 16, 64, support::invalidation(), policy);
            let before = reads();
            reports();
            let mut seeds = 0;
            let denial = support::try_install_in_memory_program_with_limits::<CheckpointProgram>(
                Default::default(),
                limits,
                |_| {
                    seeds += 1;
                },
            )
            .err()
            .expect("the declared bootstrap policy refuses");
            let application_installation::WorthQueryApplicationPreparationDenial::Graph(denial) =
                *denial
            else {
                panic!("the installation retains request admission");
            };
            use worth_query_host::facade::primary_graph::WorthQueryProviderSessionDenialKind;
            let primary_graph::WorthQueryPrimaryGraphInstallationDenialKind::ExecutionDenied {
                kind:
                    WorthQueryProviderSessionDenialKind::ExecutionResource {
                        denial: cause,
                        partition_identity,
                        policy_ancestor,
                    },
            } = denial.kind()
            else {
                panic!("the typed cause reaches the builder");
            };
            if zero_memory {
                let Resource::MemoryLimit {
                    level,
                    requested,
                    admitted,
                } = cause
                else {
                    panic!("the bootstrap retains its leased memory refusal");
                };
                assert_eq!(
                    level,
                    worth_query_host::facade::application_contribution::WorthQueryMemoryLimitLevel::Policy
                );
                assert_eq!(admitted, 0);
                assert!(requested > 0);
            } else {
                assert_eq!(cause, Resource::WorkExhausted);
            }
            assert_eq!(partition_identity, None);
            assert_eq!(policy_ancestor, zero_memory.then_some(0));
            assert_eq!(reads(), before);
            assert_eq!(seeds, 0);
            assert_eq!(reports().len(), 1);
        }
    }
}

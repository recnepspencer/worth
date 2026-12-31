//! Tier-1 tests for `worth-query-ops` (compile-fence + surface contracts).

mod suite {
    #[test]
    fn ops_surface_keeps_error_opaque_and_sized() {
        assert_eq!(
            std::mem::size_of::<worth_query_ops::Error>(),
            std::mem::size_of::<usize>()
        );
        let _: fn(
            &worth_query_ops::Error,
        ) -> Option<(
            &worth_query_ops::RecoveryPoint,
            Option<worth_query_host::BranchId>,
        )> = worth_query_ops::OpsErrorExt::speculative_cut;
        // Stranded ops return types must be nameable from `worth_query_ops`.
        assert!(std::mem::size_of::<worth_query_ops::ReplicaStatus>() > 0);
        assert!(std::mem::size_of::<worth_query_ops::BackupCut>() > 0);
        assert!(std::mem::size_of::<worth_query_ops::SettlementCounts>() > 0);
        assert!(std::mem::size_of::<worth_query_ops::InvariantSetDigest>() > 0);
        assert!(std::mem::size_of::<worth_query_ops::CommitMeta>() > 0);
    }

    #[test]
    fn borrowed_drivers_and_sealed_runtime_handles_enforce_compile_fences() {
        let t = trybuild::TestCases::new();
        t.compile_fail("tests/suite/compile_fences/borrowed_driver.rs");
        t.compile_fail("tests/suite/compile_fences/forged_supplying.rs");
    }
}

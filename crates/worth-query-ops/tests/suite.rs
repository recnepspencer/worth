//! Tier-1 tests for `worth-query-ops` (compile-fence + surface contracts).

mod suite {
    #[test]
    fn ops_surface_keeps_error_opaque_and_sized() {
        assert_eq!(
            std::mem::size_of::<worth_query_ops::Error>(),
            std::mem::size_of::<usize>()
        );
        let _: fn(&worth_query_ops::Error) -> Option<worth_query_ops::BackupId> =
            worth_query_ops::OpsErrorExt::backup_indeterminate;
        let _: fn(
            &worth_query_ops::Error,
        ) -> Option<(
            &worth_query_ops::RecoveryPoint,
            Option<worth_query_host::BranchId>,
        )> = worth_query_ops::OpenErrorExt::speculative_cut;
        // Stranded ops return types must be nameable from `worth_query_ops`.
        assert!(std::mem::size_of::<worth_query_ops::ReplicaStatus>() > 0);
        assert!(std::mem::size_of::<worth_query_ops::BackupCut>() > 0);
        assert!(std::mem::size_of::<worth_query_ops::SettlementCounts>() > 0);
        assert!(std::mem::size_of::<worth_query_ops::InvariantSetDigest>() > 0);
        assert!(std::mem::size_of::<worth_query_ops::CommitMeta>() > 0);
    }

    #[test]
    fn ops_error_ext_extracts_backup_indeterminate_id_and_ignores_unrelated_errors() {
        use worth_query_ops::OpsErrorExt;

        let id = worth_query_ops::BackupId::from_bytes([0x5a; 64]);
        let indeterminate =
            worth_query_ops::Error::from(worth_store::Error::BackupIndeterminate { id });
        assert_eq!(indeterminate.code(), "STORE_BACKUP_INDETERMINATE");
        assert_eq!(indeterminate.backup_indeterminate(), Some(id));

        let unrelated = worth_query_ops::Error::live_closed();
        assert_eq!(unrelated.backup_indeterminate(), None);

        let other_store = worth_query_ops::Error::from(worth_store::Error::OutsideCoverage);
        assert_eq!(other_store.backup_indeterminate(), None);
        assert!(other_store.is_outside_coverage());
    }

    #[test]
    fn borrowed_drivers_and_sealed_runtime_handles_enforce_compile_fences() {
        let t = trybuild::TestCases::new();
        t.compile_fail("tests/suite/compile_fences/borrowed_driver.rs");
        t.compile_fail("tests/suite/compile_fences/forged_supplying.rs");
    }
}

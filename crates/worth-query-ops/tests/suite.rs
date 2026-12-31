//! Tier-1 tests for `worth-query-ops` (compile-fence + surface contracts).

mod suite {
    #[test]
    fn ops_surface_keeps_error_opaque_and_sized() {
        assert_eq!(
            std::mem::size_of::<worth_query_ops::Error>(),
            std::mem::size_of::<usize>()
        );
    }

    #[test]
    fn borrowed_drivers_cannot_escape_into_a_background_thread() {
        trybuild::TestCases::new().compile_fail("tests/suite/compile_fences/borrowed_driver.rs");
    }
}

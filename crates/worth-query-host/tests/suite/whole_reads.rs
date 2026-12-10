//! A row is read whole only when every field is open: reading an entity
//! with a sensitive, capability or secret field whole does not compile,
//! so a reader is never refused at run time for a field it may not see.

#[test]
fn whole_reads_of_rows_with_gated_or_secret_fields_do_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/whole_read_*.rs");
}

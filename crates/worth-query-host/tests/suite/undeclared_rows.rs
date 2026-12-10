//! A typed operation on a row the program does not declare is a compile
//! error naming the program and the row, not a run-time refusal.

#[test]
fn typed_operations_on_undeclared_rows_do_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/*.rs");
}

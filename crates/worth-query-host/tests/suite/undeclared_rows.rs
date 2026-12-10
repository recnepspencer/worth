//! A typed operation on a row the program does not declare, or a write
//! of a row the running action does not declare, is a compile error
//! naming the program or action and the row, not a run-time refusal.

#[test]
fn typed_operations_on_undeclared_rows_do_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/undeclared_rows.rs");
}

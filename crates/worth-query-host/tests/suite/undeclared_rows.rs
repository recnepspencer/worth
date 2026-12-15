//! A typed operation on a row the program does not declare, or a write
//! of a row the running action does not declare, is a compile error
//! naming the program or action and the row, not a run-time refusal. A
//! type listed as one kind is not declared as another it implements.

#[test]
fn typed_operations_on_undeclared_rows_do_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/undeclared_rows.rs");
}

#[test]
fn a_type_listed_as_an_action_is_not_declared_as_an_entity() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/cross_listed_kind.rs");
}

#[test]
fn moving_a_row_requires_an_entity_write_declaration() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/move_scope_undeclared_write_entity.rs");
    cases.pass("tests/suite/ui/move_scope_declared_write_entity.rs");
}

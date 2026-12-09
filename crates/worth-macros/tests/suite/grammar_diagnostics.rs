//! Each fixture is refused by the macro itself, so it compiles without the
//! runtime crate its expansions would name.

#[test]
fn grammar_diagnostics_point_at_the_offending_token_with_the_fix() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/*.rs");
}

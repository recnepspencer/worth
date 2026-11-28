//! External-crate stable-`rustc` `trybuild` compile-pass and compile-fail fences
//! against the REAL public release dependency graph covering ALL 4 fence families
//! of `plans/database-foundation/milestone-4.md` §11.
//!
//! Each `fail_*.rs` fixture isolates ONE prohibited operation and is checked against
//! its committed `.stderr` snapshot; each `pass_*.rs` fixture is a compiling positive
//! control proving the real public crate imports and lawful APIs compile cleanly.

#[test]
fn real_crate_compile_fail_fences_all_four_families() {
    let t = trybuild::TestCases::new();
    t.pass("tests/real_ui/pass_*.rs");
    t.compile_fail("tests/real_ui/fail_*.rs");
}

//! A field holding an evolving type has no single stored image: a value
//! written in an earlier layout reads back upgraded but stays stored as
//! written. A precondition compares stored bytes and a grouped live view
//! buckets rows by them, so neither builds over such a field; nor does
//! decoding a value that could encode to no bytes.
//!
//! The refusals are post-monomorphization const asserts, which only a
//! build reaches, so the cases include a building control: with one,
//! trybuild builds every case instead of only checking it.

#[test]
fn byte_uses_of_evolving_fields_and_zero_width_decodes_do_not_build() {
    let cases = trybuild::TestCases::new();
    cases.pass("tests/suite/ui/reduce_latest_movement.rs");
    cases.compile_fail("tests/suite/ui/summary_past_wire_bound.rs");
    cases.pass("tests/suite/ui/byte_uses_of_a_canonical_field.rs");
    cases.pass("tests/suite/ui/pinned_loan.rs");
    cases.pass("tests/suite/ui/display_turn.rs");
    cases.compile_fail("tests/suite/ui/expect_an_evolving_field.rs");
    cases.compile_fail("tests/suite/ui/group_by_an_evolving_key.rs");
    cases.compile_fail("tests/suite/ui/decode_a_zero_width_value.rs");
}

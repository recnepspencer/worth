//! Which fields of a record operand a program reads: exactly those it
//! reaches by direct field access, so a host may bind that operand from
//! those fields alone; a program that reads the record whole names none.

use super::fixtures::admit;

fn fields(source: &str, slot: &str) -> Option<Vec<u32>> {
    admit(source)
        .unwrap_or_else(|error| panic!("{source}: {error:?}"))
        .operand_fields(slot)
}

#[test]
fn direct_field_access_names_exactly_the_fields_read() {
    // `Frame` declares `thickness` (0) then `material` (1).
    assert_eq!(fields("frame.thickness", "frame"), Some(vec![0]));
    assert_eq!(
        fields("frame.material == Material::Steel", "frame"),
        Some(vec![1])
    );
    assert_eq!(
        fields(
            "frame.material == Material::Steel ? frame.thickness : clear_width",
            "frame"
        ),
        Some(vec![0, 1])
    );
}

#[test]
fn a_record_read_whole_or_not_at_all_names_no_fields() {
    assert_eq!(fields("frame", "frame"), None);
    assert_eq!(fields("let f = frame; f.thickness", "frame"), None);
    assert_eq!(fields("frame == frame", "frame"), None);
    assert_eq!(fields("clear_width", "frame"), None);
}

#[test]
fn projection_skips_shadowed_names_but_keeps_the_binding_value() {
    let draft =
        worth_expr::ExpressionDraft::parse("let frame = frame.material; frame.thickness").unwrap();
    assert_eq!(
        draft
            .projected_fields("frame")
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        ["material"]
    );
}

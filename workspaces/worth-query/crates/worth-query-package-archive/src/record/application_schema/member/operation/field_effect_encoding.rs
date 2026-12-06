//! Field initialization, field writes, and aspect removal encode distinct targets.
use super::*;
#[test]
fn field_effect_targets_round_trip_with_distinct_tags() {
    let field = ApplicationOperationProgramTarget::Write {
        entity: "E".into(),
        aspect: "A".into(),
        field: "F".into(),
    };
    let removal = ApplicationOperationProgramTarget::RemoveAspect {
        entity: "E".into(),
        aspect: "A".into(),
    };
    let initialization = ApplicationOperationProgramTarget::InitializeField {
        entity: "E".into(),
        aspect: "A".into(),
        field: "F".into(),
    };
    for (target, expected) in [
        (
            field,
            vec![0, 3, 0, 0, 0, 1, b'E', 0, 0, 0, 1, b'A', 0, 0, 0, 1, b'F'],
        ),
        (
            initialization,
            vec![0, 10, 0, 0, 0, 1, b'E', 0, 0, 0, 1, b'A', 0, 0, 0, 1, b'F'],
        ),
        (removal, vec![0, 8, 0, 0, 0, 1, b'E', 0, 0, 0, 1, b'A']),
    ] {
        let mut output = crate::binary_output::BinaryOutput::with_capacity(expected.len());
        write_program_target(&mut output, &target).unwrap();
        let bytes = output.into_bytes();
        assert_eq!(bytes, expected);
        assert_eq!(
            decode_program_target(&mut BinaryInput::new(&bytes)).unwrap(),
            target
        );
    }
}

use super::*;

const NAME: &[u8] = b"\xa7example";

#[test]
fn first_occurrence_declares_one_index_and_later_occurrences_reference_it() {
    let logical = [&[0x92][..], NAME, NAME].concat();
    let encoded = [&[0x92][..], NAME, &[0xc1, 0]].concat();
    let plan = Normalization::build(&logical, |_| Ok::<_, ()>(None))
        .ok()
        .unwrap();
    let mut actual = Vec::new();
    plan.emit(&logical, |bytes| {
        actual.extend_from_slice(bytes);
        Ok::<_, ()>(())
    })
    .unwrap();
    assert_eq!(actual, encoded);
    assert_eq!(plan.body_len(), encoded.len());
    let mut expanded = Vec::new();
    assert!(decode(
        &encoded,
        logical.len(),
        |_| Ok::<_, ()>(None),
        |bytes| {
            expanded.extend_from_slice(bytes);
            Ok(())
        }
    )
    .is_ok());
    assert_eq!(expanded, logical);
}

#[test]
fn forward_reference_and_duplicate_declaration_are_malformed() {
    let forward = [&[0x92, 0xc1, 0][..], NAME].concat();
    let duplicate = [&[0x92][..], NAME, NAME].concat();
    let past_end = [&[0x92][..], NAME, &[0xc1, 1]].concat();
    for body in [forward, duplicate, past_end] {
        assert!(matches!(
            decode(&body, 1 + 2 * NAME.len(), |_| Ok::<_, ()>(None), |_| Ok(())),
            Err(Failure::Malformed),
        ));
    }
}

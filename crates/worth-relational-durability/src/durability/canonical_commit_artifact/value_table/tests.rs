use super::*;

const NAME: &[u8] = b"\xa7example";

#[test]
fn first_occurrence_declares_one_index_and_later_occurrences_reference_it() {
    let logical = [&[0x92][..], NAME, NAME].concat();
    let encoded = [&[0x92][..], NAME, &[0xc1, 0]].concat();
    let plan = Normalization::build(&[&logical], |_| Ok::<_, ()>(None))
        .ok()
        .unwrap();
    let mut actual = Vec::new();
    plan.emit(&[&logical], |bytes| {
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

#[test]
fn byte_suffixes_share_a_value_across_string_binary_and_index_encodings() {
    let bytes = vec![b'a'; 4096];
    let mut logical = vec![0x93, 0xda, 0x10, 0];
    logical.extend_from_slice(&bytes);
    logical.extend_from_slice(&[0xc5, 0x10, 0x01, 3]);
    logical.extend_from_slice(&bytes);
    logical.extend_from_slice(&[0xdc, 0x10, 0x02, 4, 5]);
    logical.extend_from_slice(&bytes);
    let plan = Normalization::build(&[&logical], |_| Ok::<_, ()>(None))
        .ok()
        .unwrap();
    let mut normalized = Vec::new();
    plan.emit(&[&logical], |piece| {
        normalized.extend_from_slice(piece);
        Ok::<_, ()>(())
    })
    .unwrap();
    assert!(normalized.len() < bytes.len() + 32);
    let mut expanded = Vec::new();
    assert!(decode(
        &normalized,
        logical.len(),
        |_| Ok::<_, ()>(None),
        |piece| {
            expanded.extend_from_slice(piece);
            Ok(())
        }
    )
    .is_ok());
    assert_eq!(expanded, logical);
}

#[test]
fn repeated_values_reference_their_declaration_in_an_earlier_slice() {
    let value = b"\xa7invoice";
    let parts: &[&[u8]] = &[&[0x92], value, value];
    let plan = Normalization::build(parts, |_| Ok::<_, ()>(None))
        .ok()
        .unwrap();
    let mut wire = Vec::new();
    plan.emit(parts, |bytes| {
        wire.extend_from_slice(bytes);
        Ok::<_, ()>(())
    })
    .unwrap();
    assert_eq!(wire, b"\x92\xa7invoice\xc1\x00");
    assert_eq!(plan.body_len(), wire.len());
}

#[test]
fn complete_slices_do_not_allow_extra_top_level_values() {
    let parts: &[&[u8]] = &[&[0x91, 1], &[2]];
    assert!(matches!(
        Normalization::build(parts, |_| Ok::<_, ()>(None)),
        Err(Failure::Malformed),
    ));
}

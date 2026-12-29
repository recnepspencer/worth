#[test]
fn heads_past_the_inline_size_carry_three_posting_trees() {
    use worth_relational::DerivedHeadWire;
    use worth_value::{decode_admitted, encode_column, DecodeBudget, WorthBinaryValue};

    // The header precedes the posting trees (no row reads, nine output
    // owners, no regions), followed immediately by the target tree.
    let owners = Some((9_u64, 9_u64));
    let targets = Some((9_u64, ((0_u128, 0_u128), (0_u64, false))));
    for flags in [1_u8, 3, 4, 6] {
        let header = (1_u64, ([7_u8; 32], (worth_id::Stamp::ZERO, flags)));
        let trees = ((None::<u64>, (owners, None::<u64>)), targets);
        let mut bytes = encode_column(&(header, trees)).unwrap().into_vec();
        bytes[..8].copy_from_slice(&DerivedHeadWire::FINGERPRINT.wire_tag().to_le_bytes());
        let head = decode_admitted::<DerivedHeadWire>(&bytes, DecodeBudget::STORED);
        if flags & 4 == 0 {
            assert_eq!(encode_column(&head.unwrap()).unwrap().as_bytes(), bytes);
        } else {
            // Bit 2 names no part of the layout.
            assert!(matches!(head, Err(worth_value::Error::OutOfRange { .. })));
        }
    }
}

#[test]
fn footprint_headers_require_both_nonempty_tree_roots() {
    use worth_relational::DerivedHeadWire;
    use worth_value::{decode_admitted, encode_column, DecodeBudget, WorthBinaryValue};

    let lane = (1_u64, (0_u8, (0_u64, None::<worth_id::EntityId>)));
    let cover = ((lane, lane), ((1_u64, 1_u64), ([0_u64; 4], [0_u64; 4])));
    let lanes = Some((2_u64, cover));
    let images = Some((1_u64, 1_u64));
    for flags in [8_u8, 10] {
        let header = (1_u64, ([7_u8; 32], (worth_id::Stamp::ZERO, flags)));
        for (roots, valid) in [
            ((images, lanes), true),
            ((None, None), false),
            ((images, None), false),
            ((None, lanes), false),
            ((Some((0, 0)), lanes), false),
            ((Some((1, 2)), lanes), false),
            ((images, Some((0, cover))), false),
        ] {
            let mut bytes = encode_column(&(header, (None::<u64>, ([4_u8; 32], roots))))
                .unwrap()
                .into_vec();
            bytes[..8].copy_from_slice(&DerivedHeadWire::FINGERPRINT.wire_tag().to_le_bytes());
            let head = decode_admitted::<DerivedHeadWire>(&bytes, DecodeBudget::STORED);
            if valid {
                assert_eq!(encode_column(&head.unwrap()).unwrap().as_bytes(), bytes);
            } else {
                assert!(matches!(head, Err(worth_value::Error::OutOfRange { .. })));
            }
        }
    }
}

#[test]
fn stage_directories_reject_reordered_duplicate_unsealed_or_ambiguous_roots() {
    use worth_relational::DerivedHeadWire;
    use worth_value::{decode_admitted, encode_column, DecodeBudget, WorthBinaryValue};

    let lane = (1_u64, (0_u8, (0_u64, None::<worth_id::EntityId>)));
    let cover = ((lane, lane), ((1_u64, 1_u64), ([0_u64; 4], [0_u64; 4])));
    let pair = (Some((1_u64, 1_u64)), Some((2_u64, cover)));
    let binding = [4_u8; 32];
    for (flags, stages, tamper) in [
        (16_u8, vec![0_u16, 1], false),
        (16, vec![0, 1], true),
        (16, vec![1, 0], false),
        (16, vec![1, 1], false),
        (16, vec![0], false),
        (16, vec![], false),
        (16, vec![], true),
        (24, vec![0, 1], false),
    ] {
        let header = (1_u64, ([7_u8; 32], (worth_id::Stamp::ZERO, flags)));
        let layers = stages
            .iter()
            .map(|&stage| (stage, pair))
            .collect::<Vec<_>>();
        let mut seal = worth_id::derive(
            worth_id::Domain::Declarations,
            &[
                b"footprint-stages-v1",
                &binding,
                encode_column(&layers).unwrap().as_bytes(),
            ],
        );
        if tamper {
            seal[0] ^= 1;
        }
        let mut bytes = encode_column(&(header, (None::<u64>, (binding, (layers, seal)))))
            .unwrap()
            .into_vec();
        bytes[..8].copy_from_slice(&DerivedHeadWire::FINGERPRINT.wire_tag().to_le_bytes());
        let head = decode_admitted::<DerivedHeadWire>(&bytes, DecodeBudget::STORED);
        if flags == 16 && (stages == [0, 1] || stages.is_empty()) && !tamper {
            assert_eq!(encode_column(&head.unwrap()).unwrap().as_bytes(), bytes);
        } else {
            assert!(matches!(head, Err(worth_value::Error::OutOfRange { .. })));
        }
    }
}

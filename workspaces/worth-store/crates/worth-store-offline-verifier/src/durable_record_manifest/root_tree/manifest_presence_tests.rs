use worth_store_physical_format::durable_artifact_checksum;

use super::*;

#[test]
fn routing_reference_accepts_only_assigned_manifest_presence_codes() {
    for (flags, valid) in [
        ([0, 0], true),
        ([1, 0], true),
        ([2, 0], false),
        ([255, 0], false),
        ([0, 1], false),
        ([1, 1], false),
    ] {
        let mut wire = reference_image(1, 0, 7);
        wire[18..20].copy_from_slice(&flags);
        let decoded = decode_reference(&wire);
        assert_eq!(decoded.is_ok(), valid, "{flags:?}");
        if let Ok(reference) = decoded {
            assert_eq!(reference.blob_manifests_absent, flags[0] == 1);
        }
    }
}

#[test]
fn sealed_routing_blocks_must_support_the_selected_absence_claim() {
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    let header = OfflineRootHeader {
        generation: 1,
        tree_identity: 9,
        node_capacity: 2,
        record_count: 1,
        next_block: 3,
        next_segment_block: 1,
        routing_root: None,
        segment_root: None,
        free_space_root: None,
        free_space_checksum: 1,
        last_inline_record: None,
        last_inline_segment: None,
    };
    let mut entry = [0; PLACEMENT_BYTES];
    write_record(&mut entry[..24]);
    entry[24] = 2; // Extent placement.
    for offset in [32, 40, 48, 64, 72] {
        entry[offset..offset + 8].copy_from_slice(&1_u64.to_le_bytes());
    }
    for (schema, class, kind, absent) in [
        (2, 0, 0, false),
        (3, 1, 0, true),
        (3, 2, 1, true),
        (3, 2, 7, false),
        (3, 2, 9, false),
        (3, 2, 13, false),
    ] {
        entry[25] = class;
        entry[26] = kind;
        let frame = block_image(format, 1, 0, schema, &entry);
        let mut wire = reference_image(1, 0, frame_seal(&frame).unwrap());
        let conservative = decode_reference(&wire).unwrap();
        assert!(decode_block(&frame, conservative, &header, format).is_ok());
        wire[18] = 1;
        let claimed_absent = decode_reference(&wire).unwrap();
        let observed = decode_block(&frame, claimed_absent, &header, format);
        assert_eq!(observed.is_ok(), absent, "route class {class}, kind {kind}");
        if !absent {
            assert_eq!(
                observed.err(),
                Some(OfflineDurableManifestDenial::ReferenceMismatch)
            );
        }
    }

    let mut child = reference_image(1, 0, 7);
    for child_presence in [0, 1] {
        child[18] = child_presence;
        let frame = block_image(format, 2, 1, 2, &child);
        let mut wire = reference_image(2, 1, frame_seal(&frame).unwrap());
        wire[18] = 1;
        let claimed_absent = decode_reference(&wire).unwrap();
        let observed = decode_block(&frame, claimed_absent, &header, format);
        assert_eq!(observed.is_ok(), child_presence == 1);
    }
}

fn reference_image(block: u64, level: u16, seal: u32) -> [u8; REFERENCE_BYTES] {
    let mut bytes = [0; REFERENCE_BYTES];
    bytes[..8].copy_from_slice(&1_u64.to_le_bytes());
    bytes[8..16].copy_from_slice(&block.to_le_bytes());
    bytes[16..18].copy_from_slice(&level.to_le_bytes());
    bytes[20..24].copy_from_slice(&seal.to_le_bytes());
    write_record(&mut bytes[24..48]);
    write_record(&mut bytes[48..72]);
    bytes
}

fn write_record(bytes: &mut [u8]) {
    bytes[..16].fill(7);
    bytes[16..24].copy_from_slice(&1_u64.to_le_bytes());
}

fn block_image(
    format: PhysicalRecordFormatDeclaration,
    block: u64,
    level: u16,
    schema: u8,
    body: &[u8],
) -> Vec<u8> {
    let payload_bytes = BLOCK_PREFIX_BYTES + body.len();
    let mut frame = vec![0; 48 + payload_bytes];
    frame[..8].copy_from_slice(b"WRST0001");
    frame[8] = 8;
    frame[9] = schema;
    frame[10..20].copy_from_slice(&format.canonical_identity_bytes());
    frame[20..22].copy_from_slice(&48_u16.to_le_bytes());
    frame[24..28].copy_from_slice(&(payload_bytes as u32).to_le_bytes());
    frame[28..36].copy_from_slice(&block.to_le_bytes());
    let payload = &mut frame[48..];
    payload[..8].copy_from_slice(&9_u64.to_le_bytes());
    payload[8..16].copy_from_slice(&block.to_le_bytes());
    payload[16..18].copy_from_slice(&level.to_le_bytes());
    payload[18..20].copy_from_slice(&1_u16.to_le_bytes());
    payload[20] = if level == 0 { 1 } else { 2 };
    payload[24..32].copy_from_slice(&1_u64.to_le_bytes());
    payload[BLOCK_PREFIX_BYTES..].copy_from_slice(body);
    let seal = durable_artifact_checksum(&[&frame[..44], &frame[48..]].concat());
    frame[44..48].copy_from_slice(&seal.to_le_bytes());
    frame
}

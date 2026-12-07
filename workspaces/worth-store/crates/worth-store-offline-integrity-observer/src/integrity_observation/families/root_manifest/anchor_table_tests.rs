//! The independent reader accepts the one root layout with an exactly sized
//! anchor table and refuses retired envelope schemas without decoding.
use super::*;

#[test]
fn offline_observer_reads_full_and_empty_anchor_tables() {
    for (count, length) in [(32, 3808), (1, 832), (0, 736)] {
        let bytes = root_wire_image(count, count);
        assert_eq!(bytes.len(), length);
        let mut counters = OfflineIntegrityObservationCounters::default();
        assert!(read_root_manifest(&bytes, &mut counters).is_ok(), "{count}");
        assert_eq!(counters.root_manifest_payload_decoder_entries, 1);
    }
}

#[test]
fn offline_observer_refuses_retired_schemas_without_decoding() {
    for schema in [3, 9, 11, 12] {
        let mut bytes = root_wire_image(32, 32);
        bytes[9] = schema;
        reseal(&mut bytes);
        let mut counters = OfflineIntegrityObservationCounters::default();
        assert!(matches!(
            read_root_manifest(&bytes, &mut counters),
            Err(OfflineIntegrityOutcome::Unsupported(_))
        ));
        assert_eq!(counters.root_manifest_payload_decoder_entries, 0);
    }
}

#[test]
fn a_padded_retired_table_is_not_the_current_layout() {
    // The retired schema-12 shape: one anchor in a table padded to 32 slots.
    let bytes = root_wire_image(1, 32);
    let mut counters = OfflineIntegrityObservationCounters::default();
    assert!(matches!(
        read_root_manifest(&bytes, &mut counters),
        Err(OfflineIntegrityOutcome::Damaged(_))
    ));
    assert_eq!(counters.root_manifest_payload_decoder_entries, 0);
}

#[test]
fn root_manifest_admits_only_assigned_routing_presence_flags() {
    for (flags, valid) in [
        ([0, 0], true),
        ([1, 0], true),
        ([2, 0], false),
        ([255, 0], false),
        ([0, 1], false),
        ([1, 1], false),
    ] {
        let mut bytes = root_wire_image(0, 0);
        bytes[114..116].copy_from_slice(&flags);
        reseal(&mut bytes);
        let mut counters = OfflineIntegrityObservationCounters::default();
        assert_eq!(
            read_root_manifest(&bytes, &mut counters).is_ok(),
            valid,
            "{flags:?}"
        );
    }
}

/// An inert wire fixture for the independent parser with `count` anchors in
/// a table of `slots` entries. It uses neither the writer's encoder nor its
/// root/anchor types. The process courtroom separately observes real
/// Store-published artifacts.
fn root_wire_image(count: usize, slots: usize) -> Vec<u8> {
    let payload_bytes = 688 + slots * 96;
    let mut bytes = vec![0; 48 + payload_bytes];
    bytes[..8].copy_from_slice(b"WRST0001");
    bytes[8..12].copy_from_slice(&[2, 2, 2, 0]);
    bytes[12..16].copy_from_slice(&16_384_u32.to_le_bytes());
    bytes[16..20].copy_from_slice(&[1, 1, 1, 24]);
    bytes[20..22].copy_from_slice(&48_u16.to_le_bytes());
    bytes[24..28].copy_from_slice(&(payload_bytes as u32).to_le_bytes());
    bytes[28..36].copy_from_slice(&1_u64.to_le_bytes());
    let payload = &mut bytes[48..];
    payload[..8].copy_from_slice(&1_u64.to_le_bytes());
    payload[8..16].copy_from_slice(&9_u64.to_le_bytes());
    payload[16..18].copy_from_slice(&2_u16.to_le_bytes());
    payload[24..32].copy_from_slice(&32_u64.to_le_bytes());
    payload[32..40].copy_from_slice(&2_u64.to_le_bytes());
    payload[40] = 1;
    let routing = &mut payload[48..120];
    routing[..8].copy_from_slice(&1_u64.to_le_bytes());
    routing[8..16].copy_from_slice(&1_u64.to_le_bytes());
    routing[16..18].copy_from_slice(&4_u16.to_le_bytes());
    routing[20..24].copy_from_slice(&31_u32.to_le_bytes());
    write_record(&mut routing[24..48], 1);
    write_record(&mut routing[48..72], 32);
    payload[152..156].copy_from_slice(&43_u32.to_le_bytes());
    payload[224..232].copy_from_slice(&1_u64.to_le_bytes());
    payload[568..576].copy_from_slice(&1_u64.to_le_bytes());
    payload[680] = count as u8;
    for index in 0..count {
        let entry = &mut payload[688 + index * 96..][..96];
        let name = format!("owner.{index:02}");
        entry[..name.len()].copy_from_slice(name.as_bytes());
        write_record(&mut entry[32..56], index as u64 + 1);
        entry[56..88].fill(index as u8);
        entry[88..96].copy_from_slice(&1_u64.to_le_bytes());
    }
    reseal(&mut bytes);
    bytes
}

fn reseal(bytes: &mut [u8]) {
    let checksum = crate::integrity_observation::crc32c::crc32c(&[&bytes[..44], &bytes[48..]]);
    bytes[44..48].copy_from_slice(&checksum.to_le_bytes());
}

fn write_record(bytes: &mut [u8], ordinal: u64) {
    bytes[..16].fill(7);
    bytes[16..24].copy_from_slice(&ordinal.to_le_bytes());
}

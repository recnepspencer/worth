//! The whole-artifact checksum of a sealed frame, derived from its stored
//! frame checksum, is `durable_artifact_checksum` of its bytes, reads no
//! payload byte, and disagrees with the bytes of any frame that fails its own
//! check (`specs/lean/crc32c_field_restamp`).
use super::crc32c::{checksum, executed_rounds};
use super::durable_frame::{encode_frame, sealed_frame_artifact_checksum, DurableFrameKind};
use crate::PhysicalRecordFormatDeclaration;

fn sealed(kind: DurableFrameKind, payload_bytes: usize) -> Vec<u8> {
    let format = PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("canonical format");
    let payload = (0..payload_bytes)
        .map(|index| (index * 31 + payload_bytes) as u8)
        .collect::<Vec<_>>();
    encode_frame(kind, format, payload_bytes as u64, &payload)
}

#[test]
fn sealed_frame_artifact_checksum_is_the_checksum_of_every_byte() {
    for kind in [
        DurableFrameKind::RootRoutingBlock,
        DurableFrameKind::FreeSpaceManifest,
    ] {
        for payload_bytes in (0..=40).chain([999, 4048, 16336]) {
            let bytes = sealed(kind, payload_bytes);
            assert_eq!(
                sealed_frame_artifact_checksum(&bytes),
                Some(checksum(&[&bytes])),
                "{kind:?} payload {payload_bytes}"
            );
        }
    }
    assert_eq!(sealed_frame_artifact_checksum(&[0; 47]), None);
}

#[test]
fn sealed_frame_artifact_checksum_reads_only_the_header() {
    let mut rounds = Vec::new();
    for payload_bytes in [1_600 - 48, 16_000 - 48] {
        let bytes = sealed(DurableFrameKind::RootRoutingBlock, payload_bytes);
        let before = executed_rounds();
        sealed_frame_artifact_checksum(&bytes).expect("a frame");
        let after = executed_rounds();
        rounds.push((after.0 - before.0, after.1 - before.1));
    }
    assert_eq!(rounds, [(0, 48), (0, 48)], "header and checksum bytes only");
}

#[test]
fn a_frame_failing_its_own_check_never_gets_its_artifact_checksum() {
    let valid = sealed(DurableFrameKind::RootRoutingBlock, 2000);
    for corrupt in [0, 20, 44, 47, 48, 1024, valid.len() - 1] {
        let mut bytes = valid.clone();
        bytes[corrupt] ^= 0x20;
        assert_ne!(
            sealed_frame_artifact_checksum(&bytes),
            Some(checksum(&[&bytes])),
            "byte {corrupt}"
        );
    }
}

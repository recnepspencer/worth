//! A sealed WAL frame written through the scheduled append and new-file
//! write leaves the same file bytes and receipt range as the raw scheduled
//! write of those bytes; its receipt names the frame's sealed identity
//! instead of a hash of the bytes. A raw write keeps its own hashed digest.
use super::super::*;
use super::artifact_metadata_read::binding;
use crate::BackendQueueExecutionAdaptation;
use sha2::{Digest, Sha256};
use worth_proof::TransitionOutcome;
use worth_store_physical_format::wal_frame::{
    encode_admitted_wal_frame_v1, EncodedWalFrameV1, WalFrameV1EncodeRequest,
};

fn qualified(root: &std::path::Path) -> QualifiedFilesystemMedia {
    let request = FilesystemQualificationRequest::certification(
        root,
        FilesystemAccessPosture::CoordinatedServiceAccount,
    );
    match FilesystemMediaOwner::qualify(request).into_raw() {
        TransitionOutcome::Success(media) => media,
        _ => panic!("qualification failed"),
    }
}

fn frame(lsn: u64, redo: &[u8]) -> EncodedWalFrameV1 {
    let request = WalFrameV1EncodeRequest::new(1, 1, lsn, lsn + 1, b"member", redo).unwrap();
    encode_admitted_wal_frame_v1(request)
}

fn segment(media: &QualifiedFilesystemMedia) -> ArtifactTreeFile {
    let wal = ArtifactTreeDirectory::families().child("wal").unwrap();
    media.artifact_tree().create_directory(&wal).unwrap();
    wal.file("00000001.wal").unwrap()
}

/// The receipt fields a settlement compares, minus the media-local owner.
type Receipt = (u64, u64, [u8; 32]);

/// Creates the segment holding `first` and appends `second`, sealed or raw.
fn write(
    root: &std::path::Path,
    first: &EncodedWalFrameV1,
    second: &[u8],
    sealed_second: Option<&EncodedWalFrameV1>,
) -> (Receipt, Receipt, Vec<u8>) {
    let media = qualified(root);
    let tree = media.artifact_tree();
    let file = segment(&media);
    let adaptation = BackendQueueExecutionAdaptation::None;
    let range = ArtifactNewWriteRange::new(first.bytes().len() as u64).unwrap();
    let created = match sealed_second {
        Some(_) => {
            tree.write_scheduled_new_wal_frame(&file, range, first, binding(&media), adaptation)
        }
        None => {
            tree.write_scheduled_new_exact(&file, range, first.bytes(), binding(&media), adaptation)
        }
    };
    let ScheduledArtifactNewWriteOutcome::Completed(created) = created else {
        panic!("new-file write did not complete: {created:?}");
    };
    let created = created.physical();
    let range = ArtifactAppendRange::new(created.completed_bytes(), second.len() as u64).unwrap();
    let appended = match sealed_second {
        Some(frame) => {
            tree.append_scheduled_wal_frame_at(&file, range, frame, binding(&media), adaptation)
        }
        None => tree.append_scheduled_artifact_exact_at(
            &file,
            range,
            second,
            binding(&media),
            adaptation,
        ),
    };
    let ScheduledArtifactAppendOutcome::Completed(appended) = appended else {
        panic!("append did not complete: {appended:?}");
    };
    let appended = appended.physical();
    let receipts = (
        (0, created.completed_bytes(), created.payload_digest()),
        (
            appended.range().offset(),
            appended.range().byte_count(),
            appended.payload_digest(),
        ),
    );
    media.close();
    let bytes = std::fs::read(root.join("families/wal/00000001.wal")).unwrap();
    (receipts.0, receipts.1, bytes)
}

#[test]
fn sealed_frame_writes_match_raw_writes_byte_for_byte_and_report_the_frame_identity() {
    let parent = tempfile::tempdir().unwrap();
    let first = frame(10, &vec![0x11; 16_384]);
    let second = frame(11, b"second member redo");
    let sealed = write(
        &parent.path().join("sealed"),
        &first,
        second.bytes(),
        Some(&second),
    );
    let raw = write(&parent.path().join("raw"), &first, second.bytes(), None);
    assert_eq!(sealed.2, raw.2, "same file bytes");
    assert_eq!((sealed.0 .0, sealed.0 .1), (raw.0 .0, raw.0 .1));
    assert_eq!((sealed.1 .0, sealed.1 .1), (raw.1 .0, raw.1 .1));
    assert_eq!(sealed.0 .2, first.frame_digest());
    assert_eq!(sealed.1 .2, second.frame_digest());
    assert_eq!(raw.0 .2, <[u8; 32]>::from(Sha256::digest(first.bytes())));
    assert_eq!(raw.1 .2, <[u8; 32]>::from(Sha256::digest(second.bytes())));
    assert_eq!(sealed.2, [first.bytes(), second.bytes()].concat());
}

#[test]
fn a_raw_append_of_forged_frame_bytes_reports_their_own_digest() {
    let parent = tempfile::tempdir().unwrap();
    let first = frame(10, b"first");
    let second = frame(11, b"second");
    let mut forged = second.bytes().to_vec();
    let middle = forged.len() / 2;
    forged[middle] ^= 0x40;
    let (_, appended, bytes) = write(&parent.path().join("forged"), &first, &forged, None);
    assert_ne!(appended.2, second.frame_digest());
    assert_eq!(appended.2, <[u8; 32]>::from(Sha256::digest(&forged)));
    assert_eq!(bytes, [first.bytes(), &forged].concat());
}

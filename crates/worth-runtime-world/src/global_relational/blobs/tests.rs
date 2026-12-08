use super::{BlobStageDenial, BlobStaging, HomeIdentity, HomeIncarnation, LEASE_DURATION};
use worth_foundational::time::{BootEpoch, MonotonicInstant};

#[test]
fn an_expired_staging_releases_its_quota_only_after_deletion() {
    let home = HomeIdentity::from_observed_bytes([0x27; 16]).unwrap();
    let owner = BlobStaging::new(home);
    let began = MonotonicInstant::new(0, BootEpoch::new(1));
    let mut upload = owner
        .reserve(HomeIncarnation::initial(), [1; 32], began, 8)
        .unwrap();
    upload.reserve_bytes(8).unwrap();
    let staged = upload.finish([0x89; 32], 8, began).unwrap();
    assert_eq!(
        owner
            .observe_attachment(staged.id(), [2; 32], began)
            .unwrap_err(),
        BlobStageDenial::Unavailable,
    );
    assert_eq!(
        owner
            .observe_attachment(staged.id(), [1; 32], began)
            .unwrap()
            .parts(),
        (staged.id().object_bytes(), [0x89; 32], 8),
    );

    let expired = began.checked_add(LEASE_DURATION).unwrap();
    assert!(owner
        .observe_attachment(staged.id(), [1; 32], expired)
        .is_err());
    let sweep = owner.next_expired(expired).unwrap().unwrap();
    assert_eq!(sweep.id(), staged.id());
    assert!(matches!(
        owner.reserve(HomeIncarnation::initial(), [1; 32], expired, 8),
        Err(BlobStageDenial::QuotaExceeded),
    ));
    drop(sweep);
    owner.next_expired(expired).unwrap().unwrap().deleted();
    assert!(owner.next_expired(expired).unwrap().is_none());
    assert!(owner
        .reserve(HomeIncarnation::initial(), [1; 32], expired, 8)
        .is_ok());
}

#[test]
fn publication_fate_controls_staging_retirement_and_receipt_issuance() {
    use crate::global_relational::GlobalRelationalWorld;
    use crate::head_move::WorldHeadMoveFate;
    use std::sync::Arc;
    use worth_relational::facade::runtime::RelationalRuntimeApi;

    let world =
        Arc::new(GlobalRelationalWorld::memory(RelationalRuntimeApi::builder().resolve()).unwrap());
    let begin = MonotonicInstant::new(0, BootEpoch::new(1));
    let custody = world.blob_staging();
    let mut upload = custody
        .reserve(HomeIncarnation::initial(), [7; 32], begin, 16)
        .unwrap();
    upload.reserve_bytes(16).unwrap();
    let staging = upload.finish([0xab; 32], 16, begin).unwrap();
    let id = staging.id();
    let attach = || custody.observe_attachment(id, [7; 32], begin).unwrap();
    let promotion = world.claim_blob_promotion(&[attach()], begin).unwrap();
    assert!(custody.observe_attachment(id, [7; 32], begin).is_err());
    assert!(custody
        .committed_reference(id.object_bytes(), staging.digest(), 16)
        .is_err());
    promotion.settle(1, WorldHeadMoveFate::ProvenNoEffect);
    assert!(custody.published_references(1).is_empty());

    let promotion = world.claim_blob_promotion(&[attach()], begin).unwrap();
    let mut records = Vec::new();
    promotion.entry(&mut records);
    promotion.settle(2, WorldHeadMoveFate::Published);
    assert!(custody.observe_attachment(id, [7; 32], begin).is_err());
    let read = custody
        .committed_reference(id.object_bytes(), staging.digest(), 16)
        .unwrap();
    assert_eq!(&*custody.published_references(2), &[read]);

    let restored = BlobStaging::new(world.home);
    let mut entry = crate::head_move::blobs::ENTRY_TAG.to_vec();
    entry.extend(2_u64.to_le_bytes());
    entry.extend(0_u64.to_le_bytes());
    entry.extend(records);
    restored.readmit_journal(&[entry]).unwrap();
    assert_eq!(
        restored.published_references(2),
        custody.published_references(2)
    );
}

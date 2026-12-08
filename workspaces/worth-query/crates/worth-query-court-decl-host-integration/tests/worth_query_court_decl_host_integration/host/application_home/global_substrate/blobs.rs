//! Exercising governed staging through the installed program and session.
mod dst;
mod streaming;

use super::schema::{branched::*, SettingsSchema};
use super::world::{World, OWNER};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::UnitApplicationValueBinding, worth_query_identity_namespace,
    WorthQueryAction,
};
use worth_query_host::facade::{
    blobs::{BlobAccessDenial, BlobPutOptions, StagedBlobId},
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
        WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
    },
};

const ASSET: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("worth.query.global.settings.asset.v1");

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = SettingsSchema, context = BranchContext, namespace = ASSET, member,
    input = AttachAssetInput, operation = AttachAssetOp, binding = AttachAssetBinding,
    delivery = AssetAttached, result = UnitApplicationValueBinding,
    decision = WorthQueryInvariantMutationTarget<SettingsSchema, Setting>, program, principal_only,
    access(
        read_entities: [Setting];
        reads_records: [SettingFacts];
        writes_optional_records: [SettingRow::COL.asset];
    )
)]
pub struct AttachAsset {
    #[worth_query(scope = SettingRow::COL.key)]
    pub key: String,
    pub upload: u64,
    pub refuse: bool,
}

#[derive(Clone, Default)]
pub struct AttachAssetHandler(Arc<Mutex<BTreeMap<u64, StagedBlobId>>>);

impl OperationHandler<SettingsSchema, AttachAssetBinding> for AttachAssetHandler {
    fn decide(
        &self,
        input: &AttachAsset,
        reader: &mut DecisionReader<'_, '_, '_, SettingsSchema, AttachAssetBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<SettingsSchema, Setting>,
        HandlerFailure<WorthQueryOperationBodyDenial>,
    > {
        let entity = reader
            .resolve_entity(SettingRow::COL.key, input.key.clone())
            .map_err(execution)?;
        reader.write_target(&entity).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &AttachAsset,
        decision: WorthQueryInvariantMutationTarget<SettingsSchema, Setting>,
        writer: &mut CandidateWriter<'_, SettingsSchema, AttachAssetBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let staged = self
            .0
            .lock()
            .unwrap()
            .get(&input.upload)
            .copied()
            .ok_or_else(|| {
                HandlerFailure::domain_refusal("missing_upload", "Require a completed upload")
            })?;
        let entity = writer.projected_entity(&decision).map_err(execution)?;
        let pending = writer
            .attach_staged_blob(staged, SettingRow::COL.asset)
            .map_err(execution)?;
        writer.write_blob(&entity, pending).map_err(execution)?;
        if input.refuse {
            return Err(HandlerFailure::domain_refusal(
                "asset_refused",
                "The asset was refused.",
            ));
        }
        Ok(())
    }
}

fn execution(
    cause: impl std::error::Error + Send + Sync + 'static,
) -> HandlerFailure<WorthQueryOperationBodyDenial> {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

#[test]
fn stage_permission_and_raw_namespace_are_enforced_on_both_homes() {
    use worth_query_host::facade::blobs::{BlobError, BlobKey, BlobNamespace};
    for path in [None, Some(super::directory())] {
        let world = World::open(path.as_deref(), true);
        let owner = world.session(OWNER);
        let other = world.session(super::world::READER);
        assert!(matches!(
            other.blobs().begin_stage(BlobPutOptions::default()),
            Err(BlobAccessDenial::StageDenied)
        ));
        let mut upload = owner
            .blobs()
            .begin_stage(BlobPutOptions::default())
            .unwrap();
        upload.write_chunk(b"staged bytes").unwrap();
        let staged = upload.finish().unwrap();
        assert_eq!(staged.byte_len(), 12);
        let raw = world.home.blobs().unwrap();
        let namespace = BlobNamespace::parse("_worth.staged").unwrap();
        let key = BlobKey::parse("anything").unwrap();
        assert!(matches!(
            raw.open_read(&namespace, &key),
            Err(BlobError::ReservedNamespace)
        ));
    }
}

fn stage(world: &World, upload: u64, bytes: &[u8]) -> AttachAsset {
    let session = world.session(OWNER);
    let mut writer = session
        .blobs()
        .begin_stage(BlobPutOptions::default())
        .unwrap();
    writer.write_chunk(bytes).unwrap();
    let staged = writer.finish().unwrap();
    world.assets.0.lock().unwrap().insert(upload, staged.id());
    AttachAsset {
        key: super::world::KEYS[1].to_owned(),
        upload,
        refuse: false,
    }
}

#[test]
fn foreign_action_refuses_and_original_principal_can_attach_and_retry() {
    use worth_query_host::facade::WorthQuerySessionRunDenial;
    for path in [None, Some(super::directory())] {
        let world = World::open(path.as_deref(), true);
        let intent = stage(&world, 1, b"detached until committed");
        let foreign = world.session(super::world::BRANCH_ONLY);
        let before = foreign.pin_snapshot().unwrap().selected_commit().clone();
        let denial = foreign.run_with_key(intent.clone(), &1).unwrap_err();
        assert!(
            format!("{denial:?}").contains("StagedBlobUnavailable"),
            "{denial:?}"
        );
        assert_eq!(foreign.pin_snapshot().unwrap().selected_commit(), &before);
        let owner = world.session(OWNER);
        let result = owner.run_with_key(intent.clone(), &1).unwrap();
        let original = result.receipt().attached_blobs();
        assert_eq!(original.len(), 1);
        let retry = owner.run_with_key(intent, &1).unwrap_err();
        let (commit, attached) = match &retry {
            WorthQuerySessionRunDenial::AlreadyCommitted(receipt) => {
                (receipt.commit_reference(), receipt.attached_blobs())
            }
            other => panic!("matching retry did not resolve its commit: {other:?}"),
        };
        assert_eq!(commit, result.receipt().commit_reference());
        assert_eq!(attached, original);
    }
}

#[test]
fn expired_staging_reclaims_the_backing_bytes_on_both_homes() {
    use std::time::Duration;
    use worth_execution::time::{ControlledTime, TimeSampler};
    use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
    for path in [None, Some(super::directory())] {
        let time = Arc::new(ControlledTime::at_unix_secs(50));
        let clock =
            WorthQueryAdmissionClock::from_sampler(Arc::new(TimeSampler::new(time.clone())));
        let world = World::open_at(path.as_deref(), true, clock);
        let bytes = b"these bytes never attach";
        let intent = stage(&world, 1, bytes);
        let owner = world.session(OWNER);
        let before = owner.pin_snapshot().unwrap().selected_commit().clone();
        let refused = owner
            .run_with_key(
                AttachAsset {
                    refuse: true,
                    ..intent.clone()
                },
                &1,
            )
            .unwrap_err();
        assert!(format!("{refused:?}").contains("asset_refused"));
        assert_eq!(owner.pin_snapshot().unwrap().selected_commit(), &before);
        assert!(matches!(
            owner.blobs().open_field_read(
                (SettingRow::COL.key, super::world::KEYS[1].to_owned()),
                SettingRow::COL.asset,
            ),
            Err(BlobAccessDenial::FieldUnavailable)
        ));
        assert_eq!(
            owner
                .blobs()
                .reclaim_unreferenced(64)
                .unwrap()
                .reclaimed_bytes,
            0
        );
        time.advance(Duration::from_secs(16 * 60));
        let report = owner.blobs().reclaim_unreferenced(64).unwrap();
        assert_eq!(report.reclaimed_bytes, bytes.len() as u64);
        let denial = owner.run_with_key(intent, &2).unwrap_err();
        assert!(
            format!("{denial:?}").contains("StagedBlobUnavailable"),
            "{denial:?}"
        );
    }
}

#[test]
fn revocation_applies_to_a_blob_read_from_the_head_and_a_pinned_snapshot() {
    use worth_query_host::facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock, branches::BranchAuthorization,
    };

    let name = super::world::KEYS[1];
    for path in [None, Some(super::directory())] {
        let authorization =
            BranchAuthorization::reading(grant_question(ChangeSetting::reference(), name))
                .staging_blobs(grant_question(ModifyGrant::reference(), name));
        let world = World::open_with_authorization(
            path.as_deref(),
            true,
            WorthQueryAdmissionClock::system(),
            Some(authorization),
        );
        let intent = stage(&world, 1, b"disclosed before revocation");
        let owner = world.session(OWNER);
        owner.run_with_key(intent, &1).unwrap();
        let pinned = owner.pin_snapshot().unwrap();
        let key = || (SettingRow::COL.key, name.to_owned());
        drop(
            pinned
                .open_field_read(key(), SettingRow::COL.asset)
                .unwrap(),
        );
        let after_open = world.home.storage().blob_reader_open_count();
        assert_eq!(after_open, 1);
        owner
            .run_with_key(
                EnableGrant {
                    key: name.to_owned(),
                    enabled: false,
                },
                &2,
            )
            .unwrap();
        assert!(matches!(
            owner.blobs().open_field_read(key(), SettingRow::COL.asset),
            Err(BlobAccessDenial::FieldUnavailable)
        ));
        assert!(matches!(
            pinned.open_field_read(key(), SettingRow::COL.asset),
            Err(BlobAccessDenial::FieldUnavailable)
        ));
        assert_eq!(world.home.storage().blob_reader_open_count(), after_open);
    }
}

#[test]
fn branch_overwrite_preserves_a_fork_pin_and_reader_until_the_last_hold_releases() {
    use std::io::Read;
    use worth_query_host::facade::branches::BranchName;

    for path in [None, Some(super::directory())] {
        let world = World::open(path.as_deref(), true);
        let owner = world.session(OWNER);
        let old = b"fork-selected bytes";
        owner.run_with_key(stage(&world, 1, old), &1).unwrap();
        let name = "blob-fork";
        let fork = super::cross_branch::cut(&world, name).unwrap();
        let forked = world.session(OWNER).on_branch(fork.branch());
        let key = || (SettingRow::COL.key, super::world::KEYS[1].to_owned());
        let pinned = forked.pin_snapshot().unwrap();
        owner
            .run_with_key(stage(&world, 2, b"replacement"), &2)
            .unwrap();
        assert_eq!(
            owner
                .blobs()
                .reclaim_unreferenced(4096)
                .unwrap()
                .reclaimed_bytes,
            0
        );
        let mut reader = pinned
            .open_field_read(key(), SettingRow::COL.asset)
            .unwrap();
        drop(pinned);
        assert_eq!(
            owner
                .blobs()
                .reclaim_unreferenced(4096)
                .unwrap()
                .reclaimed_bytes,
            0
        );
        owner
            .branches()
            .delete_branch(&BranchName::new(name).unwrap())
            .unwrap();
        assert_eq!(
            owner
                .blobs()
                .reclaim_unreferenced(4096)
                .unwrap()
                .reclaimed_bytes,
            0
        );
        let mut read = Vec::new();
        reader.read_to_end(&mut read).unwrap();
        assert_eq!(read.as_slice(), old);
        drop(reader);
        let reclaimed = owner.blobs().reclaim_unreferenced(4096).unwrap();
        assert_eq!(reclaimed.reclaimed_bytes, old.len() as u64);
    }
}

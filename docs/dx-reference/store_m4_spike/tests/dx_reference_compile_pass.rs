//! Executes the Milestone 4 DX reference against the real public WORTH crates.
#[path = "../../store_m4_scale_and_branches.rs"]
mod store_m4_scale_and_branches;

use sha2::{Digest, Sha256};
use store_m4_scale_and_branches as dx;
use worth_execution::report::Disposition;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::{
    aspects, AspectFieldLocator, AspectIdentity, AspectKey, AspectValue, CanonicalFieldPath,
    FieldKey, HomeIdentity, HomeIncarnation, LocatorAuthority, ScalarAspectType,
};
use worth_relational::facade::history::{BranchId, CommitId};
use worth_relational::facade::identity::{KindId, PartitionId};
use worth_relational::facade::runtime::{RelationalRuntime, RelationalRuntimeApi};
use worth_relational::facade::schema::{
    AspectBinding, DeclaredAspectContractBinding, EntityKindRegistration,
    KindAspectContractDeclarations, RelationalSchemaRegistry, SchemaId, SchemaVersionId,
};
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{
    AspectFieldPatch, CreateIntent, EntitySpec, MutationIntent, WorkerIntentBatch,
};
use worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator;
use worth_relational_storage::internal_port::storage::data::RelationalStorageUnavailableCause;
use worth_relational_storage::internal_port::storage::residency::chunked::member_io::ChunkMemberSource;
use worth_relational_storage::internal_port::storage::residency::chunked::value_reader::ValueLocator;
use worth_relational_storage::internal_port::storage::residency::working_set::WorkingSetAccountant;
use worth_runtime_world::facade::{
    BranchOriginIdentity, CanonicalKeyDomain, HistoricalBasisRetentionKind, HistoricalBasisRow,
    HistoricalQueryContract, HomeFrontierComponents, HomeRootManifest, PhysicalRootPointer,
    SchemaVersionIdentity, ORDERING_CANONICAL_ASC, PROJECTION_CANONICAL_FULL,
};
use worth_store_application::{
    HistoricalChunkGeometry, MemoryHistoricalBasisStore, VolatileHomeRetention,
};

fn request() -> SerialRequest {
    SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    )
}

fn name_key() -> AspectKey {
    AspectKey::new("name").unwrap()
}

fn name_patch(value: &str) -> AspectFieldPatch {
    let locator = AspectFieldLocator::new(
        LocatorAuthority::Planned,
        name_key(),
        CanonicalFieldPath::single(FieldKey::new("name").unwrap()),
    );
    AspectFieldPatch::from(std::collections::BTreeMap::from([(
        locator,
        AspectValue::String(value.to_string().into()),
    )]))
}

fn runtime() -> RelationalRuntime {
    let contract = aspects()
        .contract()
        .for_key(name_key())
        .identified_by(AspectIdentity(7))
        .at_revision(aspects().vocabulary().revision(1))
        .scalar(ScalarAspectType::String);
    let registry = RelationalSchemaRegistry::new()
        .register_entity_kind(EntityKindRegistration {
            kind_id: KindId(1),
            kind_name: "design.part".into(),
            schema_id: SchemaId("design".into()),
            schema_version_id: SchemaVersionId(1),
            aspect_contract_declarations: KindAspectContractDeclarations::new(vec![
                DeclaredAspectContractBinding {
                    binding: AspectBinding::EntityField {
                        field: FieldKey::new("name").unwrap(),
                    },
                    contract,
                },
            ]),
        })
        .unwrap();
    RelationalRuntimeApi::builder()
        .runtime_name("store-m4-dx-reference")
        .schema_registry(registry)
        .residency_budget(dx::desktop_budget())
        .build()
        .unwrap()
}

fn create_part(name: &str) -> WorkerIntentBatch {
    WorkerIntentBatch::new(format!("create-{name}")).push(MutationIntent::Create(
        CreateIntent::Entity(EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: ClientKey::raw(name),
            fields: name_patch(name),
        }),
    ))
}

#[test]
fn dx_reference_branch_lifecycle_runs_on_the_real_relational_runtime() {
    let request = request();
    let execution = ExecutionRequest::serial(&request);
    let runtime = runtime();
    let (main, a, b) = (
        BranchId("main".into()),
        BranchId("design/option-a".into()),
        BranchId("design/option-b".into()),
    );
    dx::branch_lifecycle(
        &runtime,
        &execution,
        (&main, create_part("base")),
        (&a, create_part("a")),
        (&b, create_part("b")),
    )
    .expect("branch lifecycle journey");
    assert!(
        runtime.branch_identity(&a).is_ok(),
        "archived branch stays readable"
    );
    assert!(
        runtime.branch_identity(&b).is_err(),
        "deleted branch name is retired"
    );
    assert!(
        runtime.residency_pressure().is_some(),
        "a budgeted runtime reports residency"
    );
}

#[test]
fn dx_reference_audit_cursor_resumes_across_restart_and_release_is_final() {
    let request = request();
    let execution = ExecutionRequest::serial(&request);
    let budget = dx::desktop_budget();
    let schema =
        SchemaVersionIdentity::new(SchemaId("audit".into()), SchemaVersionId(1), [3; 32]).unwrap();
    let query = HistoricalQueryContract::new(
        schema.clone(),
        CanonicalKeyDomain::Entity,
        Some(KindId(1)),
        PROJECTION_CANONICAL_FULL,
        ORDERING_CANONICAL_ASC,
    );
    let rows: Vec<HistoricalBasisRow> = (0..5)
        .map(|i| HistoricalBasisRow {
            partition_id: PartitionId(0),
            domain: CanonicalKeyDomain::Entity,
            kind_id: KindId(1),
            logical_key: format!("audit-{i:03}").into_bytes(),
            payload: format!("entry-{i}").into_bytes(),
            history_versions: vec![format!("entry-{i}-v0").into_bytes()],
        })
        .collect();
    let store = MemoryHistoricalBasisStore::new(
        HomeIdentity::from_observed_bytes([9; 16]).unwrap(),
        HomeIncarnation::initial(),
        budget,
    );
    let origin = BranchOriginIdentity::from_owner(BranchId("main".into()), [4; 32]).unwrap();
    let (commitment, _) = store
        .retain_basis(
            CommitId(42),
            origin,
            schema.clone(),
            HistoricalBasisRetentionKind::PinLease,
            rows.clone(),
            HistoricalChunkGeometry::default(),
        )
        .unwrap();
    let basis = dx::AuditBasis {
        commit_id: CommitId(42),
        commitment,
        query: &query,
        schema: &schema,
    };
    let (restarted, audited) = dx::resumable_audit(&store, &execution, &basis, budget).unwrap();
    assert_eq!(audited, rows);
    assert_eq!(
        dx::release_history(&restarted, &execution, &basis),
        Ok(Disposition::Final)
    );
}

/// Committed members read by byte range.
struct Members(Vec<(RelationalDurableMemberLocator, Vec<u8>)>);

impl ChunkMemberSource for Members {
    fn read_range(
        &self,
        member: RelationalDurableMemberLocator,
        offset: u64,
        target: &mut [u8],
    ) -> Result<usize, RelationalStorageUnavailableCause> {
        let (_, bytes) = self
            .0
            .iter()
            .find(|(l, _)| *l == member)
            .ok_or(RelationalStorageUnavailableCause::MissingMember)?;
        let tail = &bytes[offset as usize..];
        let count = tail.len().min(target.len());
        target[..count].copy_from_slice(&tail[..count]);
        Ok(count)
    }
}

#[test]
fn dx_reference_large_value_streams_in_bounded_windows() {
    let blob: Vec<u8> = (0..1024 * 1024 + 7).map(|i| (i % 251) as u8).collect();
    let digest: [u8; 32] = Sha256::digest(&blob).into();
    let member = RelationalDurableMemberLocator {
        sha256: digest,
        length: blob.len() as u64,
    };
    let locator = ValueLocator {
        member,
        offset: 0,
        length: member.length,
        value_sha256: digest,
    };
    let members = Members(vec![(member, blob)]);
    let accountant = WorkingSetAccountant::new(dx::desktop_budget());
    let window = dx::desktop_budget().streaming_window_bytes as usize;
    let mut hasher = Sha256::new();
    let streamed = dx::stream_large_value(&accountant, &members, locator, |slice| {
        assert!(slice.len() <= window);
        hasher.update(slice);
    })
    .unwrap();
    assert_eq!(
        (streamed, <[u8; 32]>::from(hasher.finalize())),
        (member.length, digest)
    );
}

#[test]
fn dx_reference_nested_fork_pins_run_on_the_real_retention_owner() {
    let retention = VolatileHomeRetention::new(|| {
        let root = |position| PhysicalRootPointer::from_retention_owner(1, position);
        HomeRootManifest::seal(
            HomeIncarnation::initial(),
            1,
            HomeFrontierComponents {
                native_root: root(10),
                world_root: root(20),
                signal_root: root(30),
                product_map_root: root(40),
            },
            [5; 32],
        )
    });
    assert_eq!(dx::nested_fork_pins(&retention), Ok(Disposition::Final));
    assert!(
        !retention.protects_frontier(1),
        "drained pins release the frontier"
    );
}

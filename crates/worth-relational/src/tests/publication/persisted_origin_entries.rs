//! Persisted origin entries agree with their reference, retained commitment and presence.
//!
//! Each court starts from a real committed source-owned birth. A second runtime
//! commits the same deterministic birth with different member content, so every
//! substituted record is one the real writer actually persisted.
use crate::history::data::CommitId;
use crate::identity::data::{EntityId, PartitionId, RelationId};
use crate::mvcc::publication::application_publication::RequiredOutputPublication;
use crate::publication::data::AuthoredRetirementRefusal;
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::tests::support::{test_owner_main_basis, OwnedOutputFixture};
use crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use sha2::{Digest, Sha256};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisFieldsPort as _;
use worth_relational_branch::internal_port::history::data::required_output_positions::presence::{
    admission, RoutePresence,
};
use worth_relational_branch::internal_port::publication::ownership::record;
use worth_relational_contracts::internal_port::schema::current_publication_ownership::{
    CATALOG, ORIGIN_ENTRY, PUBLICATION,
};
use worth_relational_contracts::internal_port::schema::data::current_publication_storage::CurrentPublicationStorage;
use worth_relational_contracts::internal_port::schema::data::RelationalSchemaRegistryFieldsPort as _;
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess as _;
use worth_relational_storage::internal_port::storage::overlay::{
    PartitionCloneMode, PartitionState,
};
use worth_relational_storage::internal_port::storage::residency::{
    RelationalRegionHeadView, RelationalResidencyDemandFailure as Failure,
};

#[test]
fn cold_readmission_refuses_a_substituted_or_dropped_entry_under_an_intact_reference() {
    let host = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let court = Court::new(execution);
    admission::validate(execution, &court.head, &court.registry()).expect("intact head admits");

    let substituted = court.substitute_entry();
    court.expect_cold_refusal(execution, &substituted);
    let dropped = court.drop_entry(execution);
    court.expect_cold_refusal(execution, &dropped);
}

#[test]
fn warm_read_refuses_persisted_entries_its_retained_commitment_does_not_carry() {
    let host = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let court = Court::new(execution);
    assert!(
        court.presence.retained.is_some(),
        "the committing runtime retains the membership it just authenticated"
    );
    court
        .warm_read(execution, &court.head)
        .expect("intact head reads warm");

    let substituted = court.substitute_entry();
    court.expect_refusal(court.warm_read(execution, &substituted));
    let dropped = court.drop_entry(execution);
    court.expect_refusal(court.warm_read(execution, &dropped));
}

#[test]
fn cold_readmission_refuses_a_resealed_reference_against_independent_presence() {
    let host = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let court = Court::new(execution);
    let mut resealed = court.substitute_entry();
    for kind in [court.storage.publication_kind, court.storage.catalog_kind] {
        court.adopt_substitute(&mut resealed, kind);
    }
    let reference = payload(
        &resealed,
        court.row(court.storage.publication_kind),
        PUBLICATION,
    );
    let catalog: record::Catalog = serde_json::from_slice(&payload(
        &resealed,
        court.row(court.storage.catalog_kind),
        CATALOG,
    ))
    .unwrap();
    let digest: [u8; 32] = Sha256::digest(&reference).into();
    assert_ne!(digest, court.presence.row_digest);
    assert!(
        catalog.routes.iter().any(|route| route.digest == digest),
        "the catalog route is resealed to the substituted reference"
    );
    court.expect_cold_refusal(execution, &resealed);
}

struct Court {
    fixture: OwnedOutputFixture,
    substitute: PartitionState,
    head: PartitionState,
    storage: CurrentPublicationStorage,
    presence: RoutePresence,
}

impl Court {
    fn new(execution: &ExecutionRequest<'_, '_>) -> Self {
        let fixture = OwnedOutputFixture::publish(execution, None);
        let other = OwnedOutputFixture::publish_with(execution, None, |birth| {
            let RequiredOutputPublication::Birth { roles, .. } = birth else {
                unreachable!("the fixture publishes a birth")
            };
            roles[0].entity_name = "substituted-output".into();
        });
        assert_eq!(other.born.commit.commit_id, fixture.born.commit.commit_id);
        let basis = test_owner_main_basis(&fixture.runtime).unwrap();
        let registry = basis.owner_inner().root.schema_authority().registry();
        let storage = (*registry.owner_current_publication_storage())
            .clone()
            .expect("owned output runtime installs current ownership");
        let presence = basis
            .owner_inner()
            .root
            .output_publication_positions
            .current_owned
            .at(fixture.source)
            .first()
            .expect("the birth records independent presence")
            .clone();
        Self {
            head: head(&fixture.runtime),
            substitute: head(&other.runtime),
            fixture,
            storage,
            presence,
        }
    }

    fn registry(&self) -> crate::schema::data::RelationalSchemaRegistry {
        test_owner_main_basis(&self.fixture.runtime)
            .unwrap()
            .owner_inner()
            .root
            .schema_authority()
            .registry()
            .clone()
    }

    fn row(&self, kind: crate::identity::data::KindId) -> usize {
        let mut slots = self
            .head
            .entity_arena
            .live_bitset
            .set_slots()
            .filter(|&slot| {
                self.head
                    .entity_arena
                    .get_slot(slot)
                    .and_then(|row| row.kind_id())
                    == Some(kind)
            });
        let slot = slots.next().expect("the birth persists this current row");
        assert!(slots.next().is_none(), "one current row of this kind");
        slot
    }

    /// Substitute the other runtime's persisted record for the same entry key.
    fn substitute_entry(&self) -> PartitionState {
        let mut head = self.head.clone();
        let entry = self.row(self.storage.origin_entry_kind);
        let ours = payload(&head, entry, ORIGIN_ENTRY);
        let theirs = payload(&self.substitute, entry, ORIGIN_ENTRY);
        assert_eq!(
            record::origin_entries::EntryKey::parse(&ours),
            record::origin_entries::EntryKey::parse(&theirs),
        );
        assert_ne!(ours, theirs);
        self.adopt_substitute(&mut head, self.storage.origin_entry_kind);
        head
    }

    fn adopt_substitute(&self, head: &mut PartitionState, kind: crate::identity::data::KindId) {
        let slot = self.row(kind);
        *head.entity_arena.metadata_history_at_mut(slot).unwrap() = self
            .substitute
            .entity_arena
            .metadata_history_at(slot)
            .unwrap()
            .clone();
    }

    /// Remove the publication's only current entry claim, keeping its reference.
    fn drop_entry(&self, execution: &ExecutionRequest<'_, '_>) -> PartitionState {
        let mut head = self.head.clone();
        let link = self.entry_link();
        head.reverse_adjacency
            .get_mut(self.row(self.storage.publication_kind))
            .expect("the publication row has incoming entry claims")
            .remove_at_for_request(
                self.storage.origin_entry_link,
                &link,
                self.fixture.born.commit.version_id,
                execution,
            )
            .unwrap();
        head
    }

    fn entry_link(&self) -> RelationId {
        let arena = &self.head.relation_arena;
        let mut links = arena.live_bitset.set_slots().filter_map(|slot| {
            let row = arena.get_slot(slot)?;
            (row.kind_id() == Some(self.storage.origin_entry_link))
                .then(|| RelationId::new(PartitionId::main(), slot as u64, row.generation()))
        });
        let link = links.next().expect("the birth links its entry");
        assert!(links.next().is_none(), "the birth has one member entry");
        link
    }

    fn warm_read(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        head: &PartitionState,
    ) -> Result<(), TransactionCommitError> {
        let slot = self.row(self.storage.publication_kind);
        let bytes = payload(head, slot, PUBLICATION);
        let reference: record::PublicationReference = serde_json::from_slice(&bytes).unwrap();
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(digest, self.presence.row_digest, "the reference is intact");
        let generation = head.entity_arena.get_slot(slot).unwrap().generation();
        let mut answer = None;
        let handoff = execution.run_native_with_checkpoint(|context| {
            let mut funding = execution
                .in_scope(|lease| ExecutionMemoryReservation::reserve_in_scope(lease, 0))
                .unwrap()
                .unwrap();
            answer = Some(
                record::origin_readback::load(
                    execution,
                    context,
                    &mut funding,
                    RelationalRegionHeadView::from_owned_partition(head),
                    EntityId::new(PartitionId::main(), slot as u64, generation),
                    &self.storage,
                    reference,
                    digest,
                    Some(&self.presence),
                )
                .map(drop),
            );
        });
        assert!(handoff.is_ok(), "{handoff:?}");
        answer.expect("warm read ran")
    }

    fn expect_refusal(&self, result: Result<(), TransactionCommitError>) {
        let Err(TransactionCommitError::Publication { error, .. }) = result else {
            panic!("expected typed custody corruption, got {result:?}");
        };
        assert_eq!(
            error.authored_retirement_refusal(),
            Some(AuthoredRetirementRefusal::CorruptCurrentOwnership {
                publication: self.publication(),
            })
        );
    }

    fn expect_cold_refusal(&self, execution: &ExecutionRequest<'_, '_>, head: &PartitionState) {
        let stop = admission::validate(execution, head, &self.registry())
            .expect_err("readmission authenticates persisted entries");
        let Failure::StorageUnavailable(stop) = stop else {
            panic!("expected current ownership corruption, got {stop:?}");
        };
        let Cause::CorruptCurrentOwnership {
            publication,
            source,
            ..
        } = stop.cause
        else {
            panic!("expected current ownership corruption, got {stop:?}");
        };
        assert_eq!(
            (publication, source),
            (self.publication(), self.fixture.source)
        );
    }

    fn publication(&self) -> CommitId {
        self.fixture.born.commit.commit_id
    }
}

fn head(runtime: &crate::tests::support::RelationalRuntime) -> PartitionState {
    test_owner_main_basis(runtime)
        .unwrap()
        .get_current_partition(PartitionId::main())
        .expect("the committed main region is resident")
        .clone_for_mutation(PartitionCloneMode::Full, None, false)
}

fn payload(head: &PartitionState, slot: usize, aspect: &str) -> Vec<u8> {
    let history = head.entity_arena.metadata_history_at(slot).unwrap();
    let state = history
        .get(history.len() - 1)
        .and_then(|meta| meta.authoritative_aspect_state())
        .unwrap();
    record::fields(state, aspect).unwrap().1.to_vec()
}

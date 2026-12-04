//! Persisted origin entries agree with their reference, retained commitment and presence.
//!
//! The court starts from a real committed source-owned birth. The substitute
//! basis committed the same deterministic birth with different member content,
//! so every substituted record is one the real writer actually persisted.
use contracts::identity::data::primitives::KindId;
use contracts::identity::data::record_ids::{EntityId, RelationId};
use contracts::schema::current_publication_ownership::{CATALOG, ORIGIN_ENTRY, PUBLICATION};
use contracts::schema::data::current_publication_storage::CurrentPublicationStorage;
use contracts::schema::data::RelationalSchemaRegistry;
use contracts::schema::data::RelationalSchemaRegistryFieldsPort as _;
use contracts::storage::data::storage_unavailable::RelationalStorageUnavailable;
use contracts::transactions::data::outcomes::transaction_commit_error::{
    origin_denial, TransactionCommitError,
};
use sha2::{Digest, Sha256};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_relational_branch::internal_port::branch::basis::{
    AdmittedRelationalBranchBasis, AdmittedRelationalBranchBasisFieldsPort as _,
};
use worth_relational_branch::internal_port::history::data::required_output_positions::presence::{
    admission, RoutePresence,
};
use worth_relational_branch::internal_port::publication::ownership::record;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess as _;
use worth_relational_storage::internal_port::storage::overlay::{
    PartitionCloneMode, PartitionState,
};
use worth_relational_storage::internal_port::storage::residency::{
    RelationalRegionHeadView, RelationalResidencyDemandFailure as Failure,
};

/// Each readback of the selected publication's persisted current rows.
#[derive(Debug)]
pub struct OriginEntryReadback {
    /// Region readmission recomputes membership from the persisted entries.
    pub cold: Result<(), RelationalStorageUnavailable>,
    /// A warm read compares the persisted entries with the retained commitment.
    pub warm: Result<(), TransactionCommitError>,
}

#[derive(Debug)]
pub struct OriginEntryIntegrityObservation {
    pub warm_membership_retained: bool,
    pub intact: OriginEntryReadback,
    /// One persisted entry is the substitute's record for the same key.
    pub substituted: OriginEntryReadback,
    /// The publication's only current entry claim is dropped.
    pub dropped: OriginEntryReadback,
    /// The substituted entry, reference and catalog all agree with each other;
    /// only independent route presence still names the original reference.
    pub resealed: Result<(), RelationalStorageUnavailable>,
}

pub fn inspect(
    execution: &ExecutionRequest<'_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    substitute: &AdmittedRelationalBranchBasis,
    source: EntityId,
) -> Result<OriginEntryIntegrityObservation, TransactionCommitError> {
    let registry = basis.owner_inner().root.schema_authority().registry();
    let storage = (*registry.owner_current_publication_storage())
        .as_ref()
        .ok_or_else(|| fail("current ownership storage is not installed"))?;
    let presence = presence(basis, source)?;
    if presence.publication != self::presence(substitute, source)?.publication {
        return Err(fail("substitute did not commit the same publication"));
    }
    let court = Court {
        execution,
        registry,
        storage,
        head: head(basis, source)?,
        substitute: head(substitute, source)?,
        presence,
    };
    let entry = court.row(storage.origin_entry_kind)?;
    let (ours, theirs) = (
        payload(&court.head, entry, ORIGIN_ENTRY)?,
        payload(&court.substitute, entry, ORIGIN_ENTRY)?,
    );
    if ours == theirs || EntryKey::parse(&ours) != EntryKey::parse(&theirs) {
        return Err(fail("substitute entry must share its key and differ"));
    }
    let substituted = court.adopt(court.head.clone(), &[storage.origin_entry_kind])?;
    let dropped = court.drop_entry()?;
    let resealed = court.adopt(
        substituted.clone(),
        &[storage.publication_kind, storage.catalog_kind],
    )?;
    court.require_resealed(&resealed)?;
    Ok(OriginEntryIntegrityObservation {
        warm_membership_retained: court.presence.retained.is_some(),
        intact: court.readback(&court.head)?,
        substituted: court.readback(&substituted)?,
        dropped: court.readback(&dropped)?,
        resealed: court.cold(&resealed)?,
    })
}

use record::origin_entries::EntryKey;

struct Court<'a, 'r, 'l> {
    execution: &'a ExecutionRequest<'r, 'l>,
    registry: &'a RelationalSchemaRegistry,
    storage: &'a CurrentPublicationStorage,
    head: PartitionState,
    substitute: PartitionState,
    presence: RoutePresence,
}

impl Court<'_, '_, '_> {
    fn row(&self, kind: KindId) -> Result<usize, TransactionCommitError> {
        let arena = &self.head.entity_arena;
        let mut slots = arena
            .live_bitset
            .set_slots()
            .filter(|&slot| arena.get_slot(slot).and_then(|row| row.kind_id()) == Some(kind));
        match (slots.next(), slots.next()) {
            (Some(slot), None) => Ok(slot),
            _ => Err(fail(
                "the birth persists exactly one current row of each kind",
            )),
        }
    }

    /// Replace these current rows with the substitute's persisted records.
    fn adopt(
        &self,
        mut head: PartitionState,
        kinds: &[KindId],
    ) -> Result<PartitionState, TransactionCommitError> {
        for &kind in kinds {
            let slot = self.row(kind)?;
            let record = self
                .substitute
                .entity_arena
                .metadata_history_at(slot)
                .ok_or_else(|| fail("substitute row is absent"))?
                .clone();
            *head
                .entity_arena
                .metadata_history_at_mut(slot)
                .ok_or_else(|| fail("current row is absent"))? = record;
        }
        Ok(head)
    }

    /// Remove the publication's only current entry claim, keeping its reference.
    fn drop_entry(&self) -> Result<PartitionState, TransactionCommitError> {
        let mut head = self.head.clone();
        let link = self.entry_link()?;
        head.reverse_adjacency
            .get_mut(self.row(self.storage.publication_kind)?)
            .ok_or_else(|| fail("publication row has no incoming entry claims"))?
            .remove_at_for_request(
                self.storage.origin_entry_link,
                &link,
                self.presence.generation,
                self.execution,
            )
            .map_err(|cause| fail(&format!("{cause:?}")))?;
        Ok(head)
    }

    fn entry_link(&self) -> Result<RelationId, TransactionCommitError> {
        let arena = &self.head.relation_arena;
        let mut links = arena.live_bitset.set_slots().filter_map(|slot| {
            let row = arena.get_slot(slot)?;
            (row.kind_id() == Some(self.storage.origin_entry_link))
                .then(|| RelationId::new(self.head.partition_id, slot as u64, row.generation()))
        });
        match (links.next(), links.next()) {
            (Some(link), None) => Ok(link),
            _ => Err(fail("the birth links exactly one member entry")),
        }
    }

    /// The resealed reference is internally consistent; only presence disagrees.
    fn require_resealed(&self, head: &PartitionState) -> Result<(), TransactionCommitError> {
        let reference = payload(head, self.row(self.storage.publication_kind)?, PUBLICATION)?;
        let catalog: record::Catalog = serde_json::from_slice(&payload(
            head,
            self.row(self.storage.catalog_kind)?,
            CATALOG,
        )?)
        .map_err(|cause| fail(&cause.to_string()))?;
        let digest: [u8; 32] = Sha256::digest(&reference).into();
        if digest == self.presence.row_digest
            || !catalog.routes.iter().any(|route| route.digest == digest)
        {
            return Err(fail(
                "catalog route must be resealed to the substituted reference",
            ));
        }
        Ok(())
    }

    fn readback(
        &self,
        head: &PartitionState,
    ) -> Result<OriginEntryReadback, TransactionCommitError> {
        Ok(OriginEntryReadback {
            cold: self.cold(head)?,
            warm: self.warm(head)?,
        })
    }

    fn cold(
        &self,
        head: &PartitionState,
    ) -> Result<Result<(), RelationalStorageUnavailable>, TransactionCommitError> {
        match admission::validate(self.execution, head, self.registry) {
            Ok(()) => Ok(Ok(())),
            Err(Failure::StorageUnavailable(stop)) => Ok(Err(stop)),
            Err(other) => Err(fail(&format!("{other:?}"))),
        }
    }

    fn warm(
        &self,
        head: &PartitionState,
    ) -> Result<Result<(), TransactionCommitError>, TransactionCommitError> {
        let slot = self.row(self.storage.publication_kind)?;
        let bytes = payload(head, slot, PUBLICATION)?;
        let reference: record::PublicationReference =
            serde_json::from_slice(&bytes).map_err(|cause| fail(&cause.to_string()))?;
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        let generation = head
            .entity_arena
            .get_slot(slot)
            .ok_or_else(|| fail("publication row is absent"))?
            .generation();
        let id = EntityId::new(head.partition_id, slot as u64, generation);
        let execution = self.execution;
        let mut answer = None;
        let handoff = execution.run_native_with_checkpoint(|context| {
            answer = Some((|| {
                let mut funding = execution
                    .in_scope(|lease| ExecutionMemoryReservation::reserve_in_scope(lease, 0))
                    .map_err(|cause| fail(&format!("{cause:?}")))?
                    .map_err(|cause| fail(&format!("{cause:?}")))?;
                Ok(record::origin_readback::load(
                    execution,
                    context,
                    &mut funding,
                    RelationalRegionHeadView::from_owned_partition(head),
                    id,
                    self.storage,
                    reference,
                    digest,
                    Some(&self.presence),
                )
                .map(drop))
            })());
        });
        handoff.map_err(|cause| fail(&format!("{cause:?}")))?;
        answer.unwrap_or_else(|| Err(fail("warm read did not run")))
    }
}

fn presence(
    basis: &AdmittedRelationalBranchBasis,
    source: EntityId,
) -> Result<RoutePresence, TransactionCommitError> {
    basis
        .owner_inner()
        .root
        .output_publication_positions
        .current_owned
        .at(source)
        .first()
        .cloned()
        .ok_or_else(|| fail("the birth records independent route presence"))
}

fn head(
    basis: &AdmittedRelationalBranchBasis,
    source: EntityId,
) -> Result<PartitionState, TransactionCommitError> {
    Ok(basis
        .get_current_partition(source.partition_id)
        .ok_or_else(|| fail("the committed source region is resident"))?
        .clone_for_mutation(PartitionCloneMode::Full, None, false))
}

fn payload(
    head: &PartitionState,
    slot: usize,
    aspect: &str,
) -> Result<Vec<u8>, TransactionCommitError> {
    let history = head
        .entity_arena
        .metadata_history_at(slot)
        .ok_or_else(|| fail("current row is absent"))?;
    history
        .len()
        .checked_sub(1)
        .and_then(|last| history.get(last))
        .and_then(|meta| meta.authoritative_aspect_state())
        .and_then(|state| record::fields(state, aspect))
        .map(|(_, bytes)| bytes.to_vec())
        .ok_or_else(|| fail("current row has no persisted payload"))
}

fn fail(detail: &str) -> TransactionCommitError {
    origin_denial(format!("origin entry court: {detail}"))
}

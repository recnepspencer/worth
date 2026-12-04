//! Advance current custody while preserving every unchanged claim row.
use contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaningOwnerPort as _;
use contracts::schema::data::RelationalSchemaRegistryFieldsPort as _;
use worth_relational_branch::internal_port::branch::basis::{
    AdmittedRelationalBranchBasis, AdmittedRelationalBranchBasisFieldsPort as _,
};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyOwnerPort as _;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::{
    CanonicalCommitEnvelopeBody, CanonicalCommitEnvelopeBodyFieldsPort as _,
};
use worth_relational_contracts::internal_port as contracts;
pub mod claims_delta;
mod origin_entries;
pub mod successors;
use contracts::history::data::coordinates::CommitId;
use contracts::schema::current_publication_ownership::CATALOG;
use contracts::schema::current_publication_ownership::PUBLICATION;
use contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use contracts::transactions::data::primitives::RecordRef;
use worth_execution::{ExecutionRequest, MapKernelContext};
use worth_relational_branch::internal_port::branch::root_selection::SelectedRelationalBranchState;
use worth_relational_branch::internal_port::publication::ownership::read::roster::CurrentPublicationRoster;
use worth_relational_branch::internal_port::publication::ownership::record;
use worth_relational_mutation::internal_port::authority::mutation::current_records::{
    CompletedCurrentRecords as CompletedOwnership, Writer,
};
use worth_relational_mutation::internal_port::validation::engine::state_view::InvariantStateView;
use worth_relational_storage::internal_port::storage::overlay::access::OverlayStateView;
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;

pub(crate) fn complete(
    execution: &ExecutionRequest<'_, '_>,
    storage_config: &contracts::config::data::sections::StorageConfig,
    basis: &AdmittedRelationalBranchBasis,
    selected: &SelectedRelationalBranchState,
    working: &mut WorkingState,
    identities: &mut worth_relational_mutation::internal_port::authority::mutation::pending_identities::PendingMutationIdentities,
    candidate: &CanonicalCommitEnvelopeBody,
    roster: &CurrentPublicationRoster,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<CompletedOwnership, TransactionCommitError> {
    let Some(storage) = basis
        .owner_inner()
        .root
        .schema_authority()
        .registry()
        .owner_current_publication_storage()
    else {
        return Err(
            contracts::transactions::data::outcomes::transaction_commit_error::origin_denial(
                "current ownership completion requires its Native storage grammar",
            ),
        );
    };
    let mut writer = Writer::in_stage(
        execution,
        storage_config,
        basis,
        working,
        identities,
        candidate,
        context,
    )?;
    let absent_count = candidate.historical_absent_routes().count();
    if absent_count != 0 {
        let text_work = candidate
            .historical_absent_routes()
            .fold(0usize, |work, a| {
                work.saturating_add(a.meaning.family.len() + 65)
            });
        let rows = roster
            .publications
            .iter()
            .chain(&roster.codec_retired)
            .fold(roster.links.len() + 1, |rows, row| {
                rows.saturating_add(row.value.origin.members.len().saturating_mul(2))
                    .saturating_add(row.value.origin.relations.len().saturating_mul(3))
                    .saturating_add(4)
            });
        let scopes = candidate
            .output_origins()
            .count()
            .saturating_add(roster.codec_retired.len())
            .saturating_add((*candidate.owner_required_output_codec_retirements()).len())
            .saturating_add(absent_count)
            .saturating_add(1);
        writer.checkpoint(
            text_work
                .saturating_mul(rows)
                .saturating_mul(scopes)
                .saturating_mul(4),
        )?;
        writer.retain((absent_count as u64).saturating_mul(
            2 * std::mem::size_of::<contracts::identity::data::record_ids::EntityId>() as u64,
        ))?;
    }
    let mut scopes = Vec::new();
    for absence in candidate.historical_absent_routes() {
        writer.checkpoint(scopes.len() + 1)?;
        if !scopes.contains(&absence.meaning.source_scope) {
            scopes.push(absence.meaning.source_scope);
        }
    }
    for origin in candidate
        .output_origins()
        .filter(|origin| origin.source_scope_owned)
    {
        writer.checkpoint(scopes.len() + 1)?;
        if !scopes.contains(&origin.meaning.source_scope) {
            scopes.push(origin.meaning.source_scope);
        }
    }
    for row in &roster.codec_retired {
        writer.checkpoint(candidate.patch.authoritative_record_patches.len() + 1)?;
        let scope = row.value.origin.meaning.source_scope;
        if candidate
            .patch
            .authoritative_record_patches
            .iter()
            .any(|patch| {
                patch.target == RecordRef::Entity(scope)
                    && patch.structural_change
                        == contracts::publication::patch::data::record_structural_change::RecordStructuralChange::Deleted
            })
            && !scopes.contains(&scope)
        {
            scopes.push(scope);
        }
    }
    for retired in candidate.owner_required_output_codec_retirements() {
        writer.checkpoint(
            scopes.len() + roster.publications.len() + roster.codec_retired.len() + 1,
        )?;
        if roster
            .publications
            .iter()
            .chain(&roster.codec_retired)
            .any(|row| row.value.origin.meaning.same_route(&retired.meaning))
            && !scopes.contains(&retired.meaning.source_scope)
        {
            scopes.push(retired.meaning.source_scope);
        }
    }
    for scope in scopes {
        let old_catalog = roster
            .catalogs
            .iter()
            .find(|(_, catalog)| catalog.scope == scope);
        writer.retain(roster._funding.bytes())?;
        let mut routes = old_catalog.map_or_else(Vec::new, |(_, catalog)| catalog.routes.clone());
        let scope_deleted = candidate
            .patch
            .authoritative_record_patches
            .iter()
            .any(|patch| {
                patch.target == RecordRef::Entity(scope)
                    && patch.structural_change
                        == contracts::publication::patch::data::record_structural_change::RecordStructuralChange::Deleted
            });
        let successors = successors::select(candidate, scope, scope_deleted, &mut writer)?;
        let replaced = |meaning: &contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaning| {
            scope_deleted
                || candidate
                    .historical_absent_routes()
                    .any(|absence| absence.meaning.same_route(meaning))
                || candidate
                    .output_origins()
                    .any(|origin| origin.source_scope_owned && origin.meaning.same_route(meaning))
        };
        let changed = |meaning: &contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaning| {
            replaced(meaning)
                || (*candidate
                    .owner_required_output_codec_retirements())
                    .iter()
                    .any(|event| event.meaning.same_route(meaning))
        };
        for row in roster
            .publications
            .iter()
            .chain(&roster.codec_retired)
            .filter(|row| row.value.origin.meaning.source_scope == scope)
        {
            writer.checkpoint(
                candidate.output_origins().count()
                    + (*candidate.owner_required_output_codec_retirements()).len()
                    + 1,
            )?;
            if changed(&row.value.origin.meaning)
                && !successors
                    .iter()
                    .any(|(_, origin)| origin.meaning.same_route(&row.value.origin.meaning))
            {
                claims_delta::retire(
                    execution,
                    basis,
                    &mut writer,
                    storage,
                    row,
                    replaced(&row.value.origin.meaning),
                )?;
            }
        }
        routes.retain(|route| !replaced(&route.meaning));
        let has_new = !successors.is_empty();
        let catalog = if let Some((id, _)) = old_catalog {
            Some(*id)
        } else if has_new {
            let payload = record::Catalog {
                scope,
                routes: Vec::new(),
            };
            Some(writer.create_entity(
                storage.catalog_kind,
                CATALOG,
                CommitId(0),
                &payload,
                Some((storage.scope_link, scope, CommitId(0))),
            )?)
        } else {
            None
        };
        for (ordinal, origin) in successors {
            let Some(catalog) = catalog else {
                return Err(contracts::publication::ownership::read_request::corrupt(
                    origin.commit.commit_id,
                    RecordRef::Entity(scope),
                ));
            };
            let publication = origin.commit.commit_id;
            let previous = roster
                .publications
                .iter()
                .chain(&roster.codec_retired)
                .find(|row| row.value.origin.meaning.same_route(&origin.meaning));
            let custody = previous.map_or(publication, |row| row.value.custody());
            let empty = record::origin_commitment::OriginCommitment::default();
            let (prior, membership) = previous.map_or((None, &empty), |row| {
                (Some(row.value.origin.as_ref()), &row.value.membership)
            });
            let membership = membership.advance(
                execution,
                writer.context(),
                prior,
                origin,
                contracts::execution::phase_observation::HashPurpose::OwnershipOrigin,
            )?;
            let payload =
                record::PublicationReference::new(origin, ordinal, custody, membership.roots());
            let bytes = writer.encode(&payload)?;
            use sha2::Digest;
            contracts::execution::phase_observation::hash_bytes(
                contracts::execution::phase_observation::HashPurpose::OwnershipOrigin,
                bytes.len(),
            );
            let digest = sha2::Sha256::digest(&bytes).into();
            let row = if let Some(previous) = previous {
                writer.update_encoded_entity(previous.entity, PUBLICATION, custody, bytes)?;
                claims_delta::advance(execution, basis, &mut writer, storage, previous, origin)?;
                previous.entity
            } else {
                writer.create_encoded_entity(
                    storage.publication_kind,
                    PUBLICATION,
                    publication,
                    bytes,
                    Some((storage.publication_link, catalog, publication)),
                )?
            };
            origin_entries::write(
                &mut writer,
                storage,
                row,
                custody,
                previous,
                origin,
                &membership,
            )?;
            routes.push(record::Route {
                meaning: origin.meaning.clone(),
                publication,
                digest,
            });
            if previous.is_none() {
                claims_delta::insert(&mut writer, storage, row, publication, origin)?;
            }
        }
        if let Some(catalog) = catalog {
            let overlay = OverlayStateView::new(selected, writer.working);
            let after = InvariantStateView::new(&overlay, candidate.commit.version_id);
            if after.entity_metadata(scope).is_none() {
                if !routes.is_empty() {
                    return Err(contracts::publication::ownership::read_request::corrupt(
                        routes[0].publication,
                        RecordRef::Entity(scope),
                    ));
                }
                for link in &roster.links {
                    writer.checkpoint(1)?;
                    if link.kind == storage.scope_link && link.source == catalog {
                        writer.delete_relation(link.id)?;
                    }
                }
                writer.delete_entity(catalog)?;
            } else {
                writer.update_entity(
                    catalog,
                    CATALOG,
                    CommitId(0),
                    &record::Catalog { scope, routes },
                )?;
            }
        }
    }
    let completed = writer.finish();
    contracts::execution::phase_observation::ownership_rows(
        completed.effect.publication.changed_records.len(),
    );
    Ok(completed)
}

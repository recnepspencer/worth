//! Position transitions independently maintain presence; no roster row is consulted.
use super::*;
use crate::authority::mutation::current_records::CompletedCurrentRecords;
use crate::authority::mutation::current_records::Writer;
use crate::contracts::config::data::sections::StorageConfig;
use crate::contracts::durability::artifact_payload_emission::digest::MeteredSha256Sink;
use crate::contracts::execution::phase_observation::{hash_bytes, HashPurpose};
use crate::contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaningOwnerPort as _;
use crate::contracts::schema::current_publication_ownership::POSITION;
use crate::contracts::schema::data::RelationalSchemaRegistryFieldsPort as _;
use crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use crate::contracts::transactions::data::primitives::RecordRef;
use sha2::{Digest, Sha256};
use worth_execution::{ExecutionRequest, MapKernelContext};
use worth_relational_branch::internal_port::branch::basis::{
    AdmittedRelationalBranchBasis, AdmittedRelationalBranchBasisFieldsPort as _,
};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyOwnerPort as _;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::{
    CanonicalCommitEnvelopeBody, CanonicalCommitEnvelopeBodyFieldsPort as _,
};
use worth_relational_branch::internal_port::publication::ownership::{
    read::roster::CurrentPublicationRoster,
    record::{origin_commitment::OriginCommitment, PublicationReference},
};
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;

#[allow(clippy::too_many_arguments)]
pub fn complete(
    execution: &ExecutionRequest<'_, '_>,
    storage_config: &StorageConfig,
    basis: &AdmittedRelationalBranchBasis,
    working: &mut WorkingState,
    identities: &mut crate::authority::mutation::pending_identities::PendingMutationIdentities,
    candidate: &CanonicalCommitEnvelopeBody,
    roster: &CurrentPublicationRoster,
    positions: &mut Option<worth_relational_branch::internal_port::history::data::required_output_positions::RequiredOutputPublicationPositions>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<CompletedCurrentRecords, TransactionCommitError> {
    let current = &roster.positions;
    let storage = (*basis
        .owner_inner()
        .root
        .schema_authority()
        .registry()
        .owner_current_publication_storage())
    .as_ref()
    .ok_or_else(|| {
        crate::contracts::transactions::data::outcomes::transaction_commit_error::origin_denial(
            "position presence requires its installed storage",
        )
    })?;
    crate::contracts::publication::ownership::read_request::checkpoint(
        context,
        current
            .len()
            .saturating_mul(candidate.patch.authoritative_record_patches.len()) as u64
            + 1,
    )?;
    if positions.is_none()
        && current.iter().any(|(_, p)| {
            candidate
                .patch
                .authoritative_record_patches
                .iter()
                .any(|patch| {
                    patch.target == RecordRef::Entity(p.meaning.source_scope)
                        && patch.structural_change
                            == crate::contracts::publication::patch::data::record_structural_change::RecordStructuralChange::Deleted
                })
        })
    {
        *positions = Some(
            basis.owner_inner()
                .root
                .output_publication_positions
                .clone(),
        );
    }
    let mut positions = positions.as_mut();
    let mut writer = Writer::in_stage(
        execution,
        storage_config,
        basis,
        working,
        identities,
        candidate,
        context,
    )?;
    for (ordinal, origin) in candidate
        .output_origins()
        .enumerate()
        .filter(|(_, o)| o.source_scope_owned)
    {
        writer.checkpoint(current.len() + 1)?;
        let old = current
            .iter()
            .find(|(_, p)| p.meaning.same_route(&origin.meaning));
        let live = origin
            .members
            .iter()
            .any(|m| m.posture != crate::contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputRolePosture::Retire);
        let next = if live {
            let custody = old.map_or(origin.commit.commit_id, |(_, p)| p.custody());
            let empty = OriginCommitment::default();
            let (prior, proof) = if let Some((_, expected)) = old {
                let row = roster
                    .publications
                    .iter()
                    .chain(&roster.codec_retired)
                    .find(|row| row.value.origin.meaning.same_route(&expected.meaning))
                    .filter(|row| row.digest == expected.row_digest)
                    .ok_or_else(|| {
                        crate::contracts::publication::ownership::read_request::corrupt(
                            expected.publication,
                            RecordRef::Entity(expected.meaning.source_scope),
                        )
                    })?;
                (Some(row.value.origin.as_ref()), &row.value.membership)
            } else {
                (None, &empty)
            };
            // The selected prior is independently bound by our previous presence.
            // Only this owner derives the successor's expected commitment.
            let membership = proof.advance(
                execution,
                writer.context(),
                prior,
                origin,
                HashPurpose::PresenceOrigin,
            )?;
            let expected = PublicationReference::new(origin, ordinal, custody, membership.roots());
            let digest = digest_expected_publication(&mut writer, &expected)?;
            let mut next = RoutePresence::published(origin, custody, digest);
            next.retained = Some((origin.clone(), membership));
            Some(next)
        } else {
            None
        };
        if let Some(positions) = positions.as_deref_mut() {
            positions.current_owned.replace(
                execution,
                &origin.meaning,
                next.clone(),
                writer.context(),
            )?;
        }
        replace(&mut writer, storage, old, next)?;
    }
    let absence_work = candidate
        .historical_absent_routes()
        .fold(0usize, |work, event| {
            work.saturating_add(event.meaning.family.len() + 65)
        });
    if absence_work != 0 {
        writer.checkpoint(
            absence_work.saturating_mul(current.len().saturating_mul(3).saturating_add(1)),
        )?;
    }
    for event in candidate.historical_absent_routes() {
        let old = current
            .iter()
            .find(|(_, presence)| presence.meaning.same_route(&event.meaning));
        if let Some(positions) = positions.as_deref_mut() {
            positions
                .current_owned
                .replace(execution, &event.meaning, None, writer.context())?;
        }
        replace(&mut writer, storage, old, None)?;
    }
    for event in candidate.owner_required_output_codec_retirements() {
        writer.checkpoint(current.len() + 1)?;
        // A codec event for a non-opted-in route has no presence row.
        if let Some(old) = current
            .iter()
            .find(|(_, p)| p.meaning.same_route(&event.meaning))
        {
            let mut next = old.1.clone();
            next.posture = Posture::CodecRetired {
                retirement: candidate.commit.commit_id,
            };
            next.seal();
            if let Some(positions) = positions.as_deref_mut() {
                positions.current_owned.replace(
                    execution,
                    &event.meaning,
                    Some(next.clone()),
                    writer.context(),
                )?;
            }
            replace(&mut writer, storage, Some(old), Some(next))?;
        }
    }
    for old in current {
        writer.checkpoint(
            candidate.patch.authoritative_record_patches.len()
                + candidate.output_origins().count()
                + 1,
        )?;
        if !candidate
            .output_origins()
            .any(|origin| origin.meaning.same_route(&old.1.meaning))
            && !candidate
                .historical_absent_routes()
                .any(|event| event.meaning.same_route(&old.1.meaning))
            && candidate
                .patch
                .authoritative_record_patches
                .iter()
                .any(|patch| {
                    patch.target == RecordRef::Entity(old.1.meaning.source_scope)
                        && patch.structural_change
                            == crate::contracts::publication::patch::data::record_structural_change::RecordStructuralChange::Deleted
                })
        {
            if let Some(positions) = positions.as_deref_mut() {
                positions.current_owned.replace(
                    execution,
                    &old.1.meaning,
                    None,
                    writer.context(),
                )?;
            }
            replace(&mut writer, storage, Some(old), None)?;
        }
    }
    Ok(writer.finish())
}
/// The position owner serializes its own expectation directly into the hash.
fn digest_expected_publication(
    writer: &mut Writer<'_, '_, '_, '_, '_>,
    expected: &PublicationReference,
) -> Result<[u8; 32], TransactionCommitError> {
    let mut charge = |bytes| writer.checkpoint(2 * bytes);
    let mut sink = MeteredSha256Sink::new(Sha256::new(), &mut charge);
    let encoded = serde_json::to_writer(&mut sink, expected);
    let (hash, bytes, stop) = sink.into_parts();
    if let Some(stop) = stop {
        return Err(stop);
    }
    encoded.map_err(|_| {
        crate::contracts::transactions::data::outcomes::transaction_commit_error::origin_denial(
            "Native route presence could not encode the expected publication",
        )
    })?;
    hash_bytes(
        HashPurpose::PresenceOrigin,
        usize::try_from(bytes).unwrap_or(usize::MAX),
    );
    Ok(hash.finalize().into())
}

fn replace(
    writer: &mut Writer<'_, '_, '_, '_, '_>,
    storage: &crate::contracts::schema::data::current_publication_storage::CurrentPublicationStorage,
    old: Option<&PresenceRow>,
    next: Option<RoutePresence>,
) -> Result<(), TransactionCommitError> {
    if let Some((id, _)) = old {
        if let Some(next) = next {
            return writer.update_entity(*id, POSITION, next.publication, &next);
        }
        // The position owner owns exactly this private source link.
        let links = writer.current_links(*id, storage.position_link)?;
        for link in links {
            writer.delete_relation(link)?;
        }
        writer.delete_entity(*id)
    } else if let Some(next) = next {
        writer
            .create_entity(
                storage.position_kind,
                POSITION,
                next.publication,
                &next,
                Some((
                    storage.position_link,
                    next.meaning.source_scope,
                    CommitId(0),
                )),
            )
            .map(|_| ())
    } else {
        Ok(())
    }
}

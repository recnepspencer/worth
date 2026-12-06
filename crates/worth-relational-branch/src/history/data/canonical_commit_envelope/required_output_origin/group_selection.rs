//! Exact route/member selection within a multi-route canonical retirement.
use worth_relational_contracts::internal_port::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaningOwnerPort as _;
use super::*;
use crate::{history::data::CodecRetirementClosureStop as Stop, identity::data::RelationId};
use std::sync::Arc;
use worth_execution::MapKernelContext;
use crate::transactions::data::primitives::RecordRef;

impl CanonicalCommitEnvelopeBody {
    /// Whether the commit's producer rosters partition its authored and output touches.
    pub fn partitions_output_touches(&self) -> bool {
        self.coupled_authored_publication
            .as_ref()
            .is_some_and(|entry| {
                entry.edit_output_partition().is_some()
                    || entry.sources.settlement_sources().is_some()
            })
    }

    /// The exact producer writes of an edit with a certified partition.
    pub fn edit_output_touches(&self) -> Option<impl Iterator<Item = (&RecordRef, &worth_relational_contracts::internal_port::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaning)>> {
        let group = self.coupled_authored_publication.as_deref()?;
        Some(group.edit_output_partition()?.producer_writes().map(|(record, writer)| {
            (record, &group.participants[writer].origin.meaning)
        }))
    }

    /// Producer creations whose kind owner must account for them before merge.
    pub fn unclaimed_edit_creations(&self) -> impl Iterator<Item = &RecordRef> {
        self.coupled_authored_publication.iter()
            .filter_map(|group| group.edit_output_partition())
            .flat_map(|partition| partition.unclaimed_creations())
    }

    /// Every output publication this commit carries.
    pub fn output_origins(&self) -> impl Iterator<Item = &Arc<CanonicalRequiredOutputOrigin>> {
        self.required_output_origin
            .iter()
            .chain(
                self.historical_output_selection
                    .iter()
                    .flat_map(|event| event.publications.iter()),
            )
            .chain(
                self.producer_cascade_retirement
                    .iter()
                    .flat_map(|event| event.publications.iter()),
            )
            .chain(
                self.authored_cascade_retirement
                    .iter()
                    .flat_map(|event| event.publications.iter()),
            )
            .chain(
                self.authored_cascade_restoration
                    .iter()
                    .flat_map(|event| event.publications.iter()),
            )
            .chain(
                self.coupled_authored_publication
                    .iter()
                    .flat_map(|event| event.output_origins()),
            )
    }

    /// The one output whose producer wrote this whole commit. A commit that also
    /// carries an authored part, a cascade or a selection of history has none.
    pub fn sole_producer_output(&self) -> Option<&CanonicalRequiredOutputOrigin> {
        let shared = self.required_output_materialization.is_some()
            || self.coupled_authored_publication.is_some()
            || self.producer_cascade_retirement.is_some()
            || self.authored_cascade_retirement.is_some()
            || self.authored_cascade_restoration.is_some()
            || self.historical_output_selection.is_some();
        match shared {
            true => None,
            false => self.required_output_origin.as_deref(),
        }
    }

    fn validate_cascade_header(&self, context: &mut MapKernelContext<'_, '_>) -> Result<(), Stop> {
        if let Some(event) = &self.coupled_authored_publication {
            return self.validate_coupled_authored_header(event, context);
        }
        self.validate_historical_selection_header(context)?;
        self.validate_restoration_header(context)?;
        self.validate_producer_retirement_header(context)?;
        let Some(event) = &self.authored_cascade_retirement else {
            return Ok(());
        };
        self.validate_authored_retirement_components(event, false, context)
    }

    pub(super) fn validate_authored_retirement_components(
        &self,
        event: &CanonicalAuthoredRetirement,
        allow_empty: bool,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<(), Stop> {
        use crate::mvcc::publication::application_publication::output_meaning::RequiredOutputRolePosture as Posture;
        use crate::publication::patch::data::RecordStructuralChange as Change;
        use crate::transactions::data::primitives::RecordRef;
        let charge = super::super::super::codec_retirement_closure::charge;
        charge(context, self.patch.authoritative_record_patches.len() + 1)?;
        if (!allow_empty && !event.owned_members && event.publications.is_empty())
            || self.producer_cascade_retirement.is_some()
            || self.required_output_origin.is_some()
            || !self.patch.authoritative_record_patches.iter().any(|patch| {
                patch.target == RecordRef::Entity(event.anchor)
                    && patch.structural_change == Change::Deleted
            })
        {
            return Err("copied or mixed canonical authored cascade".into());
        }
        for (index, anchor) in event.anchors().enumerate() {
            charge(
                context,
                index + self.patch.authoritative_record_patches.len() + 1,
            )?;
            if event.anchors().take(index).any(|prior| prior == anchor)
                || !self.patch.authoritative_record_patches.iter().any(|patch| {
                    patch.target == RecordRef::Entity(anchor)
                        && patch.structural_change == Change::Deleted
                })
            {
                return Err("canonical cascade repeats or omits an authored anchor".into());
            }
        }
        for (index, origin) in event.publications.iter().enumerate() {
            charge(
                context,
                origin
                    .members
                    .len()
                    .saturating_mul(event.co_anchors.len() + 1)
                    + 1,
            )?;
            self.validate_output_origin_header(origin, context)?;
            if !origin.source_scope_owned
                || origin.publication.predecessor().is_none()
                || origin.members.iter().any(|member| {
                    member.posture != Posture::Retire || event.contains_anchor(member.id)
                })
            {
                return Err("canonical cascade contains an unowned or live publication".into());
            }
            for prior in &event.publications[..index] {
                charge(
                    context,
                    origin.meaning.family.len()
                        + prior.meaning.family.len()
                        + 64
                        + origin.members.len().saturating_mul(prior.members.len()),
                )?;
                if prior.meaning.same_route(&origin.meaning)
                    || origin
                        .members
                        .iter()
                        .any(|member| prior.outputs.binary_search(&member.id).is_ok())
                {
                    return Err("canonical cascade repeats a route or member".into());
                }
            }
            let mut source = origin.meaning.source_scope;
            for _ in 0..event.publications.len() {
                charge(context, event.co_anchors.len() + 1)?;
                if event.contains_anchor(source) {
                    break;
                }
                let mut parent = None;
                for candidate in &event.publications {
                    charge(context, candidate.members.len() + 1)?;
                    if candidate.outputs.binary_search(&source).is_ok() {
                        parent = Some(candidate.meaning.source_scope);
                    }
                }
                source = parent.ok_or("canonical cascade has a different source owner")?;
            }
            if !event.contains_anchor(source) {
                return Err("canonical cascade source ownership is cyclic".into());
            }
        }
        Ok(())
    }
}

/// The envelope owner alone mints this immutable, envelope-bound validation result.
#[derive(Clone, Copy)]
pub struct ValidatedOutputOrigins<'a> {
    envelope: &'a CanonicalCommitEnvelopeBody,
}

impl CanonicalCommitEnvelopeBody {
    pub(crate) fn validate_output_origins(
        &self,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<ValidatedOutputOrigins<'_>, Stop> {
        self.validate_cascade_header(context)?;
        // Group validators certify their complete origin rosters. A standalone
        // publication has no component validator to establish that fact.
        if self.producer_cascade_retirement.is_none()
            && let Some(origin) = &self.required_output_origin
        {
            super::super::super::codec_retirement_closure::charge(
                context,
                origin.members.len() + 1,
            )?;
            self.validate_output_origin_header(origin, context)?;
        }
        Ok(ValidatedOutputOrigins { envelope: self })
    }
}

impl<'a> ValidatedOutputOrigins<'a> {
    pub fn output_origin_for_entity(
        &self,
        id: EntityId,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<&'a Arc<CanonicalRequiredOutputOrigin>, Stop> {
        for origin in self.envelope.output_origins() {
            super::super::super::codec_retirement_closure::charge(
                context,
                (usize::BITS - origin.outputs.len().leading_zeros()) as usize + 1,
            )?;
            if origin.outputs.binary_search(&id).is_ok() {
                return Ok(origin);
            }
        }
        Err("exact member has no canonical publication".into())
    }

    pub fn output_origin_for_relation(
        &self,
        id: RelationId,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<&'a Arc<CanonicalRequiredOutputOrigin>, Stop> {
        for origin in self.envelope.output_origins() {
            super::super::super::codec_retirement_closure::charge(
                context,
                origin.relations.len() + 1,
            )?;
            if origin.relations.iter().any(|edge| edge.id == id) {
                return Ok(origin);
            }
        }
        Err("incident relation is outside complete publication membership".into())
    }

    pub fn output_origin_for_route(
        &self,
        meaning: &crate::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaning,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<&'a Arc<CanonicalRequiredOutputOrigin>, Stop> {
        for origin in self.envelope.output_origins() {
            super::super::super::codec_retirement_closure::charge(
                context,
                origin.meaning.family.len() + meaning.family.len() + 65,
            )?;
            if origin.meaning.same_route(meaning) {
                return Ok(origin);
            }
        }
        Err("exact route has no canonical publication".into())
    }
}

impl<'a> ValidatedOutputOrigins<'a> {
    pub fn envelope(&self) -> &'a CanonicalCommitEnvelopeBody {
        self.envelope
    }
}

/// Owns the exact immutable envelope whose header was admitted. No raw-envelope
/// constructor or mutation surface can separate the header proof from its data.
#[derive(Clone)]
pub struct OwnedValidatedOutputOrigins {
    envelope: Arc<CanonicalCommitEnvelope>,
}

impl OwnedValidatedOutputOrigins {
    pub fn validate(
        envelope: Arc<CanonicalCommitEnvelope>,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Self, Stop> {
        envelope.validate_output_origins(context)?;
        Ok(Self { envelope })
    }

    pub fn as_view(&self) -> ValidatedOutputOrigins<'_> {
        ValidatedOutputOrigins {
            envelope: &self.envelope,
        }
    }
}

impl std::ops::Deref for OwnedValidatedOutputOrigins {
    type Target = Arc<CanonicalCommitEnvelope>;
    fn deref(&self) -> &Self::Target {
        &self.envelope
    }
}

impl OwnedValidatedOutputOrigins {
    pub fn materialization_origin_for_record(
        &self,
        record: &crate::transactions::data::primitives::RecordRef,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<&Arc<CanonicalRequiredOutputOrigin>, Stop> {
        self.as_view()
            .materialization_origin_for_record(record, context)
    }

    pub fn materialization_origin_for_route(
        &self,
        meaning: &crate::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaning,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<&Arc<CanonicalRequiredOutputOrigin>, Stop> {
        self.as_view()
            .materialization_origin_for_route(meaning, context)
    }

    pub fn output_origin_for_entity(
        &self,
        id: EntityId,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<&Arc<CanonicalRequiredOutputOrigin>, Stop> {
        self.as_view().output_origin_for_entity(id, context)
    }
    pub fn output_origin_for_relation(
        &self,
        id: RelationId,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<&Arc<CanonicalRequiredOutputOrigin>, Stop> {
        self.as_view().output_origin_for_relation(id, context)
    }
    pub fn output_origin_for_route(
        &self,
        meaning: &crate::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaning,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<&Arc<CanonicalRequiredOutputOrigin>, Stop> {
        self.as_view().output_origin_for_route(meaning, context)
    }
}

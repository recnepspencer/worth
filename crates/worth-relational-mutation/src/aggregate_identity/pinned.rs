//! Ordinary aggregate acquisition from the existing owner-issued immutable pin.
use super::cohorts::scoped::EndpointAvailability;
use super::funding::{self, BuildResult, FundingFailure, PlanDenial};
use super::observations::{Acquisition, AggregateReadObservations};
use super::proposal::pin_read::{RetractedAggregateRead, ScopedProjection};
use super::retention_extent as extent;
use crate::contracts::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use crate::contracts::graph_member::key::{NativeMemberKey, ProjectedMemberCoordinate};
use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::EntityId;
use crate::validation::engine::state_view::InvariantStateView;
use worth_execution::{ExecutionRequest, MapKernelFailure};
use worth_relational_branch::internal_port::branch::root::RelationalBranchRootState;
use worth_relational_branch::internal_port::history::retention::selected_snapshot::VisibilitySnapshotBasis;

use super::selection::AggregateSelection;
use worth_foundational::facade::AggregateDefinitionIdentity;

pub mod contract;
pub mod coordination;
pub mod denial;
pub mod lineage;
pub mod lookup;
pub mod member;
pub mod named;
pub mod proposed;
pub mod resolution;
pub mod result;
pub(super) mod witness;
pub use denial::{PinnedAggregateReadDenial, PinnedAggregateReadDenialKind};
pub use lineage::read_aggregate_lineage;
pub use lineage::{PinnedAggregateLineageRead, PinnedAggregateLineageScope};
pub use result::PinnedAggregateRead;
pub use witness::{
    AdjacencyRevision, EntityRevision, PinnedAggregateReadOptions, PinnedAggregateTouchedWitness,
    RelationEdgeStep,
};

/// A source-qualified selection and optional narrowing constraints. Only the
/// actual pinned receiver and original request grant read/execution authority.
pub struct PinnedAggregateReadScope<'input, Projection = EntityId> {
    selection: AggregateSelection,
    member: NativeMemberKey,
    _projection: std::marker::PhantomData<fn() -> Projection>,
    limits: coordination::Limits<'input>,
    options: PinnedAggregateReadOptions,
}
impl<'input> PinnedAggregateReadScope<'input> {
    pub fn new(relation: KindId, member: EntityId) -> Self {
        Self {
            selection: AggregateSelection::Orbit {
                relation,
                definition: None,
            },
            member: member.into(),
            _projection: std::marker::PhantomData,
            limits: coordination::Limits::default(),
            options: PinnedAggregateReadOptions::default(),
        }
    }
    /// Select the actual installed component/orbit definition without relation ambiguity.
    pub fn for_definition(definition: AggregateDefinitionIdentity, member: EntityId) -> Self {
        Self {
            selection: AggregateSelection::Definition(definition),
            member: member.into(),
            _projection: std::marker::PhantomData,
            limits: coordination::Limits::default(),
            options: PinnedAggregateReadOptions::default(),
        }
    }
}
impl<'input> PinnedAggregateReadScope<'input, NativeMemberKey> {
    /// A descriptor selects within this genuine broad pin; it grants no
    /// standalone source or mutation authority. The read verifies the actual
    /// installed domain/case and full carrier generation at that exact root.
    pub fn for_projected_definition(
        definition: AggregateDefinitionIdentity,
        member: ProjectedMemberCoordinate,
    ) -> Self {
        Self::for_member_definition(
            definition,
            NativeMemberKey::Projected(std::sync::Arc::new(member).into()),
        )
    }
    /// Descriptive tagged member selection. The actual pinned read validates
    /// the installed domain, case and carrier generation before returning data.
    pub fn for_member_definition(
        definition: AggregateDefinitionIdentity,
        member: NativeMemberKey,
    ) -> Self {
        Self {
            selection: AggregateSelection::Definition(definition),
            member,
            _projection: std::marker::PhantomData,
            limits: coordination::Limits::default(),
            options: PinnedAggregateReadOptions::default(),
        }
    }
}
impl<'input, Projection> PinnedAggregateReadScope<'input, Projection> {
    pub fn with_options(mut self, options: PinnedAggregateReadOptions) -> Self {
        self.options = options;
        self
    }
    pub fn with_work_limit(mut self, maximum: Option<u64>) -> Self {
        self.limits.maximum_work = maximum;
        self
    }
    pub fn with_control(mut self, control: &'input dyn Fn() -> Result<(), Cause>) -> Self {
        self.limits.control = Some(control);
        self
    }
}

pub fn read_aggregate_scope<Projection>(
    basis: &VisibilitySnapshotBasis,
    runtime_identity: u64,
    candidate: Option<&super::AggregateCandidateRead>,
    execution: &ExecutionRequest<'_, '_>,
    scope: PinnedAggregateReadScope<'_, Projection>,
    retracted: Option<&RetractedAggregateRead>,
    mark_unavailable: impl Fn(EntityId),
    named_read: impl Fn(
        &super::AggregateGroupScheme,
        &NativeMemberKey,
    ) -> Result<named::NamedAggregateRead, named::NamedAggregateLookupDenial>,
) -> Result<PinnedAggregateRead<Projection>, PinnedAggregateReadDenial> {
    coordination::read(
        basis,
        execution,
        scope.limits,
        |root, view, funded| {
            funded.retain(result::controls())?;
            let contract = contract::resolve(root, scope.selection, funded)?;
            let registry = root.schema_authority().registry();
            funded.witness = witness::Capture::new(scope.options);
            let mut value = read_selected(
                view,
                contract,
                registry,
                &scope.member,
                candidate,
                retracted,
                |entity| {
                    if !view.state().has_read_misses() {
                        mark_unavailable(entity);
                    }
                },
                &named_read,
                funded,
            )?;
            finish_witness(
                runtime_identity,
                contract,
                &scope.member,
                &mut value,
                funded,
            )?;
            Ok(value)
        },
        PinnedAggregateRead::finish,
    )
}

fn read_selected(
    view: &InvariantStateView<'_>,
    contract: &crate::contracts::schema::data::relation_integrity::aggregate::AggregateIdentityContractDeclaration,
    registry: &crate::contracts::schema::data::RelationalSchemaRegistry,
    member: &NativeMemberKey,
    candidate: Option<&super::AggregateCandidateRead>,
    retracted: Option<&RetractedAggregateRead>,
    mark_unavailable: impl Fn(EntityId),
    named_read: impl Fn(
        &super::AggregateGroupScheme,
        &NativeMemberKey,
    ) -> Result<named::NamedAggregateRead, named::NamedAggregateLookupDenial>,
    funded: &mut funding::AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<result::Value> {
    if let Some(scheme) = contract.group_scheme(registry) {
        member::validate_coordinate(registry, contract, member, funded)?;
        if !member::validate_resident_kind(view, contract, member, funded)? {
            mark_unavailable(member.carrier());
            return funded.invalid(PlanDenial::MemberUnavailable);
        }
        let value = named::read(contract.definition, named_read(&scheme, member), funded)?;
        capture_selected_graph(view, contract, registry, member, &value, None, funded)?;
        return Ok(value);
    }
    member::validate(view, registry, contract, member, funded).map_err(|failure| {
        if matches!(
            failure,
            MapKernelFailure::Domain(PlanDenial::MemberUnavailable)
        ) {
            mark_unavailable(member.carrier());
        }
        failure
    })?;
    let group = if let Some(retracted) = retracted {
        match retracted.projection(view, contract, member, &mark_unavailable, funded)? {
            ScopedProjection::Changed(change) => {
                let value =
                    proposed::read_change(&change, retracted.before(), contract, member, funded)?
                        .ok_or(MapKernelFailure::Domain(PlanDenial::MemberUnavailable))?;
                return Ok(value);
            }
            ScopedProjection::Unchanged(members) => {
                super::stored_read::from_members(view, contract, registry, members, funded)?
            }
        }
    } else {
        // Derived discovery uses the same retirement basis as preparation.
        let retirement = candidate.filter(|candidate| {
            candidate.has_entity_deletions && contract.source.derived_relation().is_some()
        });
        let before_root = retirement.map(|candidate| {
            RelationalBranchRootState::new(std::sync::Arc::clone(&candidate.before))
        });
        let before = before_root
            .as_ref()
            .zip(retirement)
            .map(|(root, candidate)| InvariantStateView::new(root, candidate.before_version));
        let endpoints = before.as_ref().map(|before| EndpointAvailability {
            before,
            has_entity_deletions: true,
            mark_unavailable: None,
        });
        let proposed = match candidate {
            Some(candidate) => proposed::read(candidate, contract, member, funded)?,
            None => None,
        };
        if let Some(value) = proposed {
            capture_selected_graph(
                view,
                contract,
                registry,
                member,
                &value,
                endpoints.as_ref(),
                funded,
            )?;
            return Ok(value);
        }
        super::stored_read::collect(
            view,
            contract,
            registry,
            member.clone(),
            endpoints.as_ref(),
            funded,
        )?
    };
    let lineage = super::stored_lineage::read(view, &group.stored, contract, registry, funded)?;
    funded.checkpoint(0)?;
    let value = result::Value {
        definition: contract.definition,
        identity: group.stored.record.identity,
        members: group.members,
        lineage,
        witness: None,
        walk: None,
    };
    Ok(value)
}

fn capture_selected_graph(
    view: &InvariantStateView<'_>,
    contract: &crate::contracts::schema::data::relation_integrity::aggregate::AggregateIdentityContractDeclaration,
    registry: &crate::contracts::schema::data::RelationalSchemaRegistry,
    member: &NativeMemberKey,
    value: &result::Value,
    endpoints: Option<&EndpointAvailability<'_, '_>>,
    work: &mut funding::AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<()> {
    if work.witness.is_some() {
        let seeds = super::cohorts::single_seed(member, work)?;
        let groups =
            super::cohorts::member_groups(&seeds, view, contract, registry, endpoints, work)?;
        if groups.len() != 1
            || !super::cohorts::scoped::same_members(&groups[0], &value.members, work)?
        {
            return work.invalid(PlanDenial::InvalidStoredIdentity);
        }
    }
    Ok(())
}

fn finish_witness(
    runtime_identity: u64,
    contract: &crate::contracts::schema::data::relation_integrity::aggregate::AggregateIdentityContractDeclaration,
    selected: &NativeMemberKey,
    value: &mut result::Value,
    work: &mut funding::AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<()> {
    if let Some(capture) = work.witness.take() {
        let successor_requested = capture.options.include_successor_walk_edges;
        let captured = capture.finish(selected, &value.members, work)?;
        if successor_requested && !matches!(contract.source,
            crate::contracts::schema::data::relation_integrity::aggregate::source::AggregateIdentitySource::Components { .. }
            | crate::contracts::schema::data::relation_integrity::aggregate::source::AggregateIdentitySource::DerivedComponents { .. })
            && captured.ordered_walk_edges.is_empty()
        {
            return work.invalid(PlanDenial::InvalidPermutation);
        }
        if successor_requested && let Some(kind) = contract.source.orbit_relation() {
            value.walk = Some(witness::physical_walk(
                runtime_identity,
                contract.member_kind,
                kind,
                &captured.ordered_walk_edges,
                work,
            )?);
        }
        value.witness = Some(captured);
    }
    Ok(())
}

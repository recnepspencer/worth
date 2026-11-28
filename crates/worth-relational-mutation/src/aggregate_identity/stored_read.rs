//! Strict stored groups use the same funded Native graph traversal and decoder.
use super::funding::PlanDenial;
use super::{cohorts, funding, retention_extent as extent};
use crate::contracts::graph_member::key::NativeMemberKey as Member;
use crate::contracts::schema::data::relation_integrity::aggregate::source::AggregateIdentitySourceOwnerPort as _;
use crate::contracts::schema::data::relation_integrity::aggregate::AggregateIdentityContractDeclaration;
use crate::contracts::schema::data::RelationalSchemaRegistry;
use crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use crate::validation::engine::state_view::InvariantStateView;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_execution::{ChargedBytes, ExecutionMemoryReservation};
use worth_foundational::facade::AggregateIdentity;

pub(super) struct StoredAggregateRead {
    pub(super) contract: AggregateIdentityContractDeclaration,
    pub(super) identity: AggregateIdentity,
    pub(super) members: BTreeSet<Member>,
    _retention: Option<Arc<ExecutionMemoryReservation>>,
}
struct StoredValue {
    contract: AggregateIdentityContractDeclaration,
    identity: AggregateIdentity,
    members: BTreeSet<Member>,
}
pub(super) struct StoredGroup {
    pub(super) stored: cohorts::StoredAggregate,
    pub(super) members: BTreeSet<Member>,
}

pub(super) fn collect(
    view: &InvariantStateView<'_>,
    contract: &AggregateIdentityContractDeclaration,
    registry: &RelationalSchemaRegistry,
    member: Member,
    endpoints: Option<&cohorts::scoped::EndpointAvailability<'_, '_>>,
    work: &mut funding::AggregateWork<'_, '_, '_, '_>,
) -> funding::BuildResult<StoredGroup> {
    work.retain(extent::seed())?;
    let seeds = BTreeSet::from([member]);
    let mut groups = cohorts::member_groups(&seeds, view, contract, registry, endpoints, work)?;
    if groups.len() != 1 {
        return work.invalid(PlanDenial::InvalidPermutation);
    }
    let members = groups.pop().expect("one complete group checked");
    from_members(view, contract, registry, members, work)
}

pub(super) fn from_members(
    view: &InvariantStateView<'_>,
    contract: &AggregateIdentityContractDeclaration,
    registry: &RelationalSchemaRegistry,
    members: BTreeSet<Member>,
    work: &mut funding::AggregateWork<'_, '_, '_, '_>,
) -> funding::BuildResult<StoredGroup> {
    let stored = cohorts::read_stored_group(
        view,
        &members,
        contract,
        registry,
        &mut BTreeMap::new(),
        work,
    )?;
    Ok(StoredGroup { stored, members })
}
impl ChargedBytes for StoredValue {
    fn additional_charged_bytes(&self) -> u64 {
        self.members.len() as u64 * extent::tree_entry::<Member, ()>()
            + extent::arc_backing::<StoredAggregateRead>()
            + extent::arc_backing::<ExecutionMemoryReservation>()
            + self.contract.source.owned_bytes()
    }
}

pub(super) fn in_custom_scope(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &InvariantStateView<'_>,
    contract: &AggregateIdentityContractDeclaration,
    registry: &RelationalSchemaRegistry,
    member: Member,
    allowance: &mut dyn FnMut(
        u64,
    ) -> Result<
        (),
        crate::contracts::execution::denial_cause::RelationalExecutionDenialCause,
    >,
) -> Result<Arc<StoredAggregateRead>, TransactionCommitError> {
    let (value, retention) = funding::run_custom_read(execution, allowance, |work| {
        work.retain(
            extent::arc_backing::<StoredAggregateRead>()
                + extent::arc_backing::<ExecutionMemoryReservation>()
                + contract.source.owned_bytes(),
        )?;
        let group = collect(view, contract, registry, member, None, work)?;
        Ok(StoredValue {
            contract: contract.clone(),
            identity: group.stored.record.identity,
            members: group.members,
        })
    })?;
    Ok(Arc::new(StoredAggregateRead {
        contract: value.contract,
        identity: value.identity,
        members: value.members,
        _retention: retention.map(Arc::new),
    }))
}

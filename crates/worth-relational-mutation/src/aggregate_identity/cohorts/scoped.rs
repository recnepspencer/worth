//! Close only the requested cohort across the committed and retracted images.
use super::*;

pub(in crate::internal_port::aggregate_identity) struct EndpointAvailability<'view, 'state> {
    pub(in crate::internal_port::aggregate_identity) before: &'view InvariantStateView<'state>,
    pub(in crate::internal_port::aggregate_identity) has_entity_deletions: bool,
    pub(in crate::internal_port::aggregate_identity) mark_unavailable:
        Option<&'view dyn Fn(EntityId)>,
}

impl EndpointAvailability<'_, '_> {
    /// Called only after the candidate acquisition found a missing endpoint.
    pub(super) fn accept_absent(
        &self,
        entity: EntityId,
        work: &mut AggregateWork<'_, '_, '_, '_>,
    ) -> BuildResult<()> {
        work.checkpoint(1)?;
        if self.before.entity_metadata(entity).is_some() {
            return work.acquired(Acquisition::Entity);
        }
        if let Some(mark) = self.mark_unavailable {
            mark(entity);
        }
        work.invalid(PlanDenial::MemberUnavailable)
    }
}

pub(in crate::internal_port::aggregate_identity) enum ScopedCohorts {
    Unchanged(BTreeSet<Member>),
    Changed(CollectedCohorts),
}

pub(in crate::internal_port::aggregate_identity) fn collect(
    contract: &AggregateIdentityContractDeclaration,
    registry: &RelationalSchemaRegistry,
    before: &InvariantStateView<'_>,
    after: &InvariantStateView<'_>,
    member: &Member,
    has_entity_deletions: bool,
    mark_unavailable: &dyn Fn(EntityId),
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<ScopedCohorts> {
    let endpoints = EndpointAvailability {
        before,
        has_entity_deletions,
        mark_unavailable: Some(mark_unavailable),
    };
    let mut prior = Discovered::default();
    let mut proposed = Discovered::default();
    work.retain(extent::vector_entry::<Member>())?;
    let mut pending = vec![member.clone()];
    // A split needs the sibling fragments in the prior cohort. A merge needs
    // the other prior owners from the proposed cohort. Close over both images.
    let mut selected_witness = None;
    while let Some(member) = pending.pop() {
        let capture = work.witness.take();
        prior.discover(
            before,
            None,
            contract,
            registry,
            &member,
            &mut pending,
            work,
        )?;
        work.witness = capture;
        proposed.discover(
            after,
            Some(&endpoints),
            contract,
            registry,
            &member,
            &mut pending,
            work,
        )?;
        if let Some(capture) = work.witness.take() {
            selected_witness = Some(capture);
        }
    }
    work.witness = selected_witness;
    if let ([old], [current]) = (prior.groups.as_slice(), proposed.groups.as_slice())
        && same_members(old, current, work)?
    {
        return Ok(ScopedCohorts::Unchanged(proposed.groups.pop().unwrap()));
    }
    match finish(
        contract,
        registry,
        before,
        prior.groups,
        proposed.groups,
        work,
    )? {
        Cohorts::Unnamed(cohorts) => Ok(ScopedCohorts::Changed(cohorts)),
        Cohorts::Named(_) => work.invalid(PlanDenial::DefinitionUnavailable),
    }
}

pub(in crate::internal_port::aggregate_identity) fn same_members(
    old: &BTreeSet<Member>,
    current: &BTreeSet<Member>,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<bool> {
    if old.len() != current.len() {
        return Ok(false);
    }
    for (old, current) in old.iter().zip(current) {
        super::super::membership::key_lookup(old, 1, work)?;
        super::super::membership::key_lookup(current, 1, work)?;
        if old != current {
            return Ok(false);
        }
    }
    Ok(true)
}

#[derive(Default)]
struct Discovered {
    seen: BTreeSet<Member>,
    groups: Vec<BTreeSet<Member>>,
}

impl Discovered {
    fn discover(
        &mut self,
        view: &InvariantStateView<'_>,
        endpoints: Option<&EndpointAvailability<'_, '_>>,
        contract: &AggregateIdentityContractDeclaration,
        registry: &RelationalSchemaRegistry,
        member: &Member,
        pending: &mut Vec<Member>,
        work: &mut AggregateWork<'_, '_, '_, '_>,
    ) -> BuildResult<()> {
        if !self.remember(member, work)? || view.entity_metadata(member.carrier()).is_none() {
            // A seed acquired from the other image can be newly born or retired.
            return Ok(());
        }
        work.acquired(Acquisition::Entity)?;
        work.retain(extent::tree_entry::<Member, ()>())?;
        let seeds = BTreeSet::from([member.clone()]);
        for group in member_groups(&seeds, view, contract, registry, endpoints, work)? {
            for reached in &group {
                if self.remember(reached, work)? {
                    work.retain(extent::vector_entry::<Member>())?;
                    pending.push(reached.clone());
                }
            }
            work.retain(extent::group())?;
            self.groups.push(group);
        }
        Ok(())
    }

    fn remember(
        &mut self,
        member: &Member,
        work: &mut AggregateWork<'_, '_, '_, '_>,
    ) -> BuildResult<bool> {
        crate::aggregate_identity::membership::key_lookup(member, self.seen.len(), work)?;
        if self.seen.contains(member) {
            return Ok(false);
        }
        work.retain(extent::tree_entry::<Member, ()>())?;
        crate::aggregate_identity::membership::key_lookup(member, self.seen.len(), work)?;
        Ok(self.seen.insert(member.clone()))
    }
}

//! Gate explanations use the mover's purpose on the exact root being
//! decided. Every input placement and the candidate must disclose the row.
//! A refusal is still a read and must pass the same release fence.
use crate::{Error, Home, ReleaseFence};
use std::sync::Arc;
use worth_authz::{Audience, Disclosure, RowRef};
use worth_id::{BranchId, EntityId, SchemaAspectId};
use worth_relational::{
    require_gates, BranchPolicyDecl, DbRoot, GateDisclosure, GateFence, Observation, ReadView,
    RowSpace, Snapshot,
};
impl Home {
    /// At the writer's publication instant even a settled preview can
    /// expire. Re-evaluate against the private splice, including any rebase,
    /// before admitting the record. Reuse the seal when time stood still.
    pub(super) fn check_gate_time(
        &self,
        root: &DbRoot,
        next: &DbRoot,
        gates: Option<&GateFence>,
        clock: i64,
    ) -> Result<(), Error> {
        let now = worth_value::Timestamp::from_unix_micros(clock);
        let Some(gates) = gates.filter(|g| g.landing.now != now) else {
            return Ok(());
        };
        let branch = gates.landing.target;
        let policy = self
            .schema()
            .branch_policy(root.protection(branch)?.policy())?
            .ok_or(Error::HeadMoved {
                branch,
                heads: None,
            })?;
        self.check_gates(root, policy, gates, &next.head(branch)?.snapshot, now)
    }
    /// Fast-forwards and rewinds have no commit to record a bypass.
    pub(super) fn ref_gates(
        &self,
        root: &DbRoot,
        policy: &BranchPolicyDecl,
        landing: worth_relational::GateLanding,
        destination: &Snapshot,
        (source, purpose): (Option<BranchId>, Option<worth_authz::PurposeId>),
        limits: &mut worth_relational::Validity,
    ) -> Result<(), Error> {
        let gates = GateFence {
            landing,
            source,
            purpose,
            bypassed: Vec::new(),
        };
        self.check_gates(root, policy, &gates, destination, gates.landing.now)?;
        limits.gates = Some(Box::new(gates));
        Ok(())
    }
    fn check_gates(
        &self,
        root: &DbRoot,
        policy: &BranchPolicyDecl,
        gates: &GateFence,
        destination: &Snapshot,
        now: worth_value::Timestamp,
    ) -> Result<(), Error> {
        let mut landing = gates.landing.clone();
        landing.now = now;
        let head = &root.head(landing.target)?.snapshot.rows;
        let audience = landing
            .actor
            .map(|id| Audience::new(id, landing.target, now).with_purpose(gates.purpose));
        self.gate_answer(Arc::new(root.clone()), audience, gates.source, |disclose| {
            require_gates(
                policy,
                (&landing, &gates.bypassed),
                (head, &destination.rows),
                (&self.shared.schema, &destination.indexes),
                disclose,
                root.worker_policy(),
            )
        })
    }
    pub(super) fn gate_answer<T>(
        &self,
        root: Arc<DbRoot>,
        audience: Option<Audience>,
        source: Option<BranchId>,
        decide: impl FnOnce(Option<&GateDisclosure<'_>>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let Some(actor) = audience else {
            return decide(None);
        };
        let view = |actor| ReadView::at(self.shared.schema.clone(), root.clone(), actor, None);
        let target = view(actor)?;
        let from = source
            .filter(|&id| id != actor.branch())
            .map(|id| view(actor.on_branch(id)))
            .transpose()?;
        let visible = |id, candidate: &RowSpace, aspect| {
            gate_visible(&root, (&target, from.as_ref()), id, candidate, aspect)
        };
        let answer = decide(Some(&visible));
        if matches!(
            answer,
            Err(Error::GateRefused { .. }
                | Error::FollowBudget { .. }
                | Error::Authz(worth_authz::Error::RowsOutOfReach { .. }))
        ) {
            let views: Vec<_> = std::iter::once(&target).chain(&from).collect();
            return self.release_after(ReleaseFence::Views(&views), None, || answer);
        }
        answer
    }
}

/// The preview and the publication use the same input and candidate fence.
pub(super) fn gate_visible(
    root: &DbRoot,
    (target, from): (&ReadView, Option<&ReadView>),
    id: EntityId,
    candidate: &RowSpace,
    aspect: SchemaAspectId,
) -> Result<bool, Error> {
    let shape = target.shape(aspect)?;
    // The row check precedes its fields. Open cells need no
    // additional decisions on the same placements.
    if aspect != worth_relational::PRESENCE
        && (0..shape.len()).all(|i| shape.policy(i) == Some(worth_authz::FieldPolicy::Open))
    {
        return Ok(true);
    }
    let allows = |access: &Disclosure<'_>, scope| {
        Observation::allows_field(access, RowRef::new(id, scope), &shape)
    };
    for side in std::iter::once(target).chain(from) {
        if let Some(at) = root.head(side.branch())?.snapshot.rows.placement(id)?
            && !side.disclose(|access| allows(access, at.scope))?
        {
            return Ok(false);
        }
    }
    let Some(at) = candidate.placement(id)? else {
        return Ok(true);
    };
    // The movement cannot grant itself a new way to see a witness.
    Ok(target.disclose(|access| allows(access, at.scope))?
        && target.disclose_over(candidate, |access| allows(access, at.scope))?)
}

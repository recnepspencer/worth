//! Gate explanations use the mover's purpose on the exact root being
//! decided. Every input placement and the candidate must disclose the row.
//! A refusal is still a read and must pass the same release fence.
use crate::{Error, Home, ReleaseFence};
use std::sync::Arc;
use worth_authz::Audience;
use worth_authz::{Disclosure, FieldAccess, RowRef};
use worth_id::{BranchId, EntityId, SchemaAspectId};
use worth_relational::{
    require_gates, BranchPolicyDecl, DbRoot, GateDisclosure, GateLanding, ReadView, RowSpace,
    Snapshot,
};

impl Home {
    pub(super) fn ref_gates(
        &self,
        root: &DbRoot,
        policy: &BranchPolicyDecl,
        landing: &GateLanding,
        destination: &Snapshot,
        audience: Option<Audience>,
        source: Option<BranchId>,
    ) -> Result<(), Error> {
        if policy.gates().is_empty() {
            return Ok(());
        }
        let head = &root.head(landing.target)?.snapshot.rows;
        self.gate_answer(Arc::new(root.clone()), audience, source, |disclose| {
            require_gates(
                policy,
                landing,
                (head, &destination.rows),
                &self.shared.schema,
                &destination.indexes,
                disclose,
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
        let visible = |id: EntityId, candidate: &RowSpace, aspect: SchemaAspectId| {
            let shape = target.shape(aspect)?;
            // The row check precedes its fields. Open cells need no
            // additional decisions on the same placements.
            if aspect != worth_relational::PRESENCE
                && (0..shape.len()).all(|i| shape.policy(i) == Some(worth_authz::FieldPolicy::Open))
            {
                return Ok(true);
            }
            let allows = |access: &Disclosure<'_>, scope| {
                let row = access.row(RowRef::new(id, scope), &shape)?;
                Ok(row.is_visible()
                    && (0..shape.len()).all(|i| {
                        !matches!(
                            row.field_access(i),
                            FieldAccess::Withheld | FieldAccess::Sealed
                        )
                    }))
            };
            for side in std::iter::once(&target).chain(&from) {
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
        };
        let answer = decide(Some(&visible));
        if matches!(
            answer,
            Err(Error::GateRefused { .. } | Error::Authz(worth_authz::Error::RowsOutOfReach { .. }))
        ) {
            let views: Vec<_> = std::iter::once(&target).chain(&from).collect();
            return self.release_after(ReleaseFence::Views(&views), None, || answer);
        }
        answer
    }
}

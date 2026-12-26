//! What a governed target's policy demands of a merge into it: the approval rules the merge's
//! changes trigger, who authored what it carries, and the recorded approvals of its exact plan.
//! The quorum is decided by the authz merge gate; a rule the merging actor may bypass is dropped
//! only once its quorum is unmet, and recorded as bypassed.

use super::{
    merge_inputs::MergeInputs,
    merge_touches::{touched_rows, Writes},
    proposal::Publication,
    Home,
};
use crate::Error;
use std::collections::BTreeSet;
use worth_authz::{AbilityId, Audience, AuthorSet, GateId, RowRef};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, BranchPolicyDecl, DbRoot, Facts, RowKey, RowSpace, Scope, Tx,
    RESERVED_CLUSTERS,
};

/// What a merge commit lands with, beyond the gate's admission.
#[derive(Clone, Debug, Default)]
pub(super) struct MergeAdmitted {
    /// The merging actor as the gate judged it.
    pub(crate) mover: Option<Audience>,
    pub(crate) step: Option<worth_authz::FreshAuthAdmission>,
    /// The recorded approvers the quorum counted.
    pub(crate) approvers: Vec<EntityId>,
    /// The approval rules the actor bypassed, recorded by id.
    pub(crate) bypassed: Vec<GateId>,
}

/// The evidence a merge into a governed target is judged on, beyond its
/// rows: the plan it lands and who authored what it carries.
pub(crate) struct MergeEvidence {
    pub(super) writes: Writes,
    pub(crate) proposal: crate::ApprovalProposal,
    pub(crate) authors: AuthorSet,
    /// Every row whose escalated conflict the merge resolves, with the
    /// ability its resolution needs.
    pub(crate) resolving: Vec<(RowRef, AbilityId)>,
}

/// The rules of `policy` a merge writing `keys` triggers, each with its
/// quorum, judged over the target head and source rows of `sides`.
pub(crate) fn triggered<'p>(
    policy: Option<&'p BranchPolicyDecl>,
    extra: &'p [ApprovalDecl],
    publication: &Publication,
    keys: &BTreeSet<RowKey>,
    touched: &[RowRef],
    sides: [&RowSpace; 2],
) -> Result<Vec<&'p ApprovalDecl>, Error> {
    let mut rules = Vec::new();
    for rule in policy.into_iter().flat_map(BranchPolicyDecl::approvals) {
        if (publication.composed() && matches!(rule.touch(), ApprovalTouch::Always))
            || publication.signed().is_some_and(
                |s| matches!(rule.touch(),ApprovalTouch::Aspect(a) if s.aspects.contains(&a)),
            )
            || triggers(rule.touch(), keys, touched, sides)?
        {
            rules.push(rule);
        }
    }
    for rule in extra {
        if policy
            .into_iter()
            .flat_map(BranchPolicyDecl::approvals)
            .any(|other| other.id() == rule.id())
            || rules.iter().any(|other| other.id() == rule.id())
        {
            return Err(Error::Schema("duplicate approval rule id"));
        }
        rules.push(rule);
    }
    Ok(rules)
}

fn triggers(
    touch: ApprovalTouch,
    keys: &BTreeSet<RowKey>,
    touched: &[RowRef],
    [head, source]: [&RowSpace; 2],
) -> Result<bool, Error> {
    Ok(match touch {
        ApprovalTouch::Always => !keys.is_empty(),
        ApprovalTouch::Table(table) => touched.iter().any(|row| row.entity().table() == table),
        ApprovalTouch::Scope(scope) => touched.iter().any(|row| row.scope() == scope),
        ApprovalTouch::Aspect(aspect) => {
            // The whole cell: an additive set's members, every field.
            let value = |rows: &RowSpace, key: &RowKey| -> Result<_, Error> {
                Ok(rows.get(key)?.map(|row| row.cell().clone()))
            };
            let mut changed = false;
            for key in keys
                .iter()
                .filter(|key| key.bundled() && key.aspect() == aspect)
            {
                if value(head, key)? != value(source, key)? {
                    changed = true;
                    break;
                }
            }
            changed
        }
    })
}
impl Home {
    /// Whether a merge of `inputs` into `target`, a fast-forward by its history, must still land
    /// as a merge commit, judged over the source keys `keys` (all of them for the merge itself;
    /// a preview judges only those its principal may read): the source changed a row of an
    /// aspect with manual fields, which only a merge decides; the target's policy triggers an
    /// approval rule, whose approvers only a commit records; or the source is not reconciled to
    /// a program declaring unique keys, whose claims over the rows it lands only a commit writes
    /// (a moved ref would stamp the target reconciled without them).
    pub(super) fn lands_by_commit(
        &self,
        root: &DbRoot,
        (target, source): (BranchId, BranchId),
        inputs: &MergeInputs,
        keys: &BTreeSet<RowKey>,
        publication: &Publication,
    ) -> Result<bool, Error> {
        let schema = &self.shared.schema;
        let reconciled = root.reference(source)?.reconciled;
        if !schema.unique().is_empty() && !reconciled.covers(schema.invariant_digest()) {
            return Ok(true);
        }
        let manual = |key: &RowKey| {
            key.scope() == Scope::Branch
                && key.cluster() < RESERVED_CLUSTERS
                && schema
                    .aspect(key.aspect())
                    .is_ok_and(|decl| !decl.manual_rule().is_none())
        };
        if keys.iter().any(manual) {
            return Ok(true);
        }
        let reference = root.reference(target)?;
        let head = &root.head(target)?.snapshot.rows;
        // Preserve the target's own pre-retirement state for undo and replay.
        // A possible witness suffices, regardless of any hidden dependents.
        if schema.has_authored_witnesses() {
            for key in keys {
                let row = key.entity();
                if *key == worth_relational::directory_key(row)
                    && !schema.authored_witnesses(row.table())
                    && !schema.emitted(row.table())
                    && head.placement(row)?.is_some()
                    && inputs.source.placement(row)?.is_none()
                {
                    return Ok(true);
                }
            }
        }
        let facts = Facts::new(&root.home_rows, head);
        let protection = facts.protection(target, reference.sharing.protection());
        facts.settle()?;
        let policy = schema.branch_policy(protection.policy())?;
        let sides = [head, &inputs.source];
        let touched = inputs.touched(schema, keys, head, None)?;
        Ok(!triggered(
            policy,
            &publication.extra_rules().collect::<Vec<_>>(),
            publication,
            keys,
            &touched,
            sides,
        )?
        .is_empty())
    }
}

/// The rows whose escalated manual conflicts `tx`'s merge resolved, each at its partition on the
/// target head and on the source — a row the source inserted, or moved, is decided where the
/// source holds it — with the ability its resolution needs.
pub(crate) fn resolving(tx: &Tx, source: &RowSpace) -> Result<Vec<(RowRef, AbilityId)>, Error> {
    let mut rows = Vec::new();
    for &(key, ability) in tx.resolved() {
        let keys = BTreeSet::from([key]);
        for row in touched_rows(&keys, [tx.branch_draft().base(), source])? {
            rows.push((row, ability));
        }
    }
    Ok(rows)
}

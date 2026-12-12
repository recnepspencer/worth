//! What a governed target's policy demands of a merge into it: the
//! approval rules the merge's changes trigger, who authored what it
//! carries, and the recorded approvals of its exact plan. The quorum is
//! decided by the authz merge gate; a rule the merging actor may bypass is
//! dropped only once its quorum is unmet, and recorded as bypassed.

use std::collections::BTreeSet;

use worth_authz::{AbilityId, Audience, AuthorSet, GateId, RowRef};
use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::MergePlanDigest;

use super::merge_gate::{touched_rows, Writes};
use super::merge_inputs::MergeInputs;
use super::Home;
use crate::commit::{DbRoot, Tx};
use crate::constraints::Facts;
use crate::git::CommitNode;
use crate::rows::{RowKey, RowSpace, Scope, RESERVED_CLUSTERS};
use crate::schema::{ApprovalDecl, ApprovalTouch, BranchPolicyDecl};
use crate::Error;

/// What a merge commit lands with, beyond the gate's admission.
#[derive(Clone, Debug, Default)]
pub(super) struct MergeAdmitted {
    /// The merging actor as the gate judged it.
    pub(crate) mover: Option<Audience>,
    /// The recorded approvers the quorum counted.
    pub(crate) approvers: Vec<EntityId>,
    /// The approval rules the actor bypassed, recorded by id.
    pub(crate) bypassed: Vec<GateId>,
}

/// The evidence a merge into a governed target is judged on, beyond its
/// rows: the plan it lands and who authored what it carries.
pub(crate) struct MergeEvidence {
    pub(super) writes: Writes,
    pub(crate) digest: MergePlanDigest,
    pub(crate) authors: AuthorSet,
    /// Every row whose escalated conflict the merge resolves, with the
    /// ability its resolution needs.
    pub(crate) resolving: Vec<(RowRef, AbilityId)>,
}

/// Who authored every commit `from` holds that no base does: each one's
/// recorded principal, and, for a pick or revert, whoever authored the
/// commit it replays, followed to its origin — a replayed merge commit
/// with every commit it merged in. Unknown when any commit on the way
/// records no principal: who wrote it cannot be told apart from an
/// approver.
pub(crate) fn authors_of(
    root: &DbRoot,
    from: CommitId,
    bases: &[CommitId],
) -> Result<AuthorSet, Error> {
    let mut authors = CommitAuthors::default();
    if !authors.record_range(root, from, bases)? {
        return Ok(AuthorSet::Unknown);
    }
    authors.finish(root, None)
}

/// Record the actor and follow each replay origin once. Merge reviews
/// include whole contributions. Actions restrict them to one subject.
#[derive(Default)]
pub(super) struct CommitAuthors {
    actors: BTreeSet<EntityId>,
    replays: Vec<CommitId>,
}

impl CommitAuthors {
    pub(super) fn record(&mut self, node: &CommitNode) -> bool {
        let Some(meta) = node.meta.account() else {
            return false;
        };
        self.actors.insert(meta.actor);
        self.replays.extend(meta.replayed_from);
        true
    }

    fn record_range(
        &mut self,
        root: &DbRoot,
        from: CommitId,
        bases: &[CommitId],
    ) -> Result<bool, Error> {
        for base in bases {
            for commit in root.graph.exclusive(from, *base)? {
                if !self.record(&commit) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// A replay applies the delta relative to the mainline parent.
    /// Charge source ancestry to the same walk as the action subject.
    fn record_contributions(
        &mut self,
        root: &DbRoot,
        (first, other): (CommitId, CommitId),
        subject: Option<&mut (EntityId, usize)>,
    ) -> Result<bool, Error> {
        let Some((entity, remaining)) = subject else {
            let bases = root.graph.merge_bases(first, other)?;
            return self.record_range(root, other, &bases);
        };
        if *remaining == 0 {
            return Err(worth_merge::Error::WalkBudgetExhausted.into());
        }
        let commits = root.graph.exclusive_with_budget(other, first, remaining)?;
        for commit in commits {
            let touched = commit
                .writes
                .load()?
                .iter()
                .any(|write| write.key.bundled() && write.key.entity() == *entity);
            if touched && !self.record(&commit) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn finish(
        mut self,
        root: &DbRoot,
        mut subject: Option<(EntityId, usize)>,
    ) -> Result<AuthorSet, Error> {
        if subject.is_some() && self.actors.is_empty() {
            return Ok(AuthorSet::Unknown);
        }
        let mut seen = BTreeSet::new();
        while let Some(id) = self.replays.pop() {
            if !seen.insert(id) {
                continue;
            }
            if let Some((_, remaining)) = &mut subject {
                if *remaining == 0 {
                    return Err(worth_merge::Error::WalkBudgetExhausted.into());
                }
                *remaining -= 1;
            }
            let node = root.commit(id)?;
            if !self.record(&node) {
                return Ok(AuthorSet::Unknown);
            }
            let Some((first, others)) = node.parents.split_first() else {
                continue;
            };
            for other in others {
                if !self.record_contributions(root, (*first, *other), subject.as_mut())? {
                    return Ok(AuthorSet::Unknown);
                }
            }
        }
        Ok(AuthorSet::Known(self.actors))
    }
}

/// The rules of `policy` a merge writing `keys` triggers, each with its
/// quorum, judged over the target head and source rows of `sides`.
pub(crate) fn triggered<'p>(
    policy: &'p BranchPolicyDecl,
    keys: &BTreeSet<RowKey>,
    touched: &[RowRef],
    sides: [&RowSpace; 2],
    candidate: Option<&RowSpace>,
) -> Result<Vec<&'p ApprovalDecl>, Error> {
    let mut rules = Vec::new();
    for rule in policy.approvals() {
        if triggers(rule.touch(), keys, touched, sides)?
            || (matches!(rule.touch(), ApprovalTouch::Aspect(_))
                && match candidate {
                    Some(after) => triggers(rule.touch(), keys, touched, [sides[0], after])?,
                    None => false,
                })
        {
            rules.push(rule);
        }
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
    /// Whether a merge of `inputs` into `target`, a fast-forward by its
    /// history, must still land as a merge commit, judged over the source
    /// keys `keys` (all of them for the merge itself; a preview judges only
    /// those its principal may read): the source changed a row of an
    /// aspect with manual fields, which only a merge decides, or the
    /// target's policy triggers an approval rule, whose approvers only a
    /// commit records.
    pub(super) fn lands_by_commit(
        &self,
        root: &DbRoot,
        target: BranchId,
        inputs: &MergeInputs,
        keys: &BTreeSet<RowKey>,
    ) -> Result<bool, Error> {
        let schema = &self.shared.schema;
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
        let facts = Facts::new(&root.home_rows, head);
        let protection = facts.protection(target, reference.sharing.protection());
        facts.settle()?;
        let Some(policy) = schema.branch_policy(protection.policy())? else {
            return Ok(false);
        };
        let sides = [head, &inputs.source];
        let touched = inputs.touched(schema, keys, head, None)?;
        Ok(!triggered(policy, keys, &touched, sides, None)?.is_empty())
    }
}

/// The rows whose escalated manual conflicts `tx`'s merge resolved, each
/// at its partition on the target head and on the source — a row the
/// source inserted, or moved, is decided where the source holds it — with
/// the ability its resolution needs.
pub(crate) fn resolving(tx: &Tx, source: &RowSpace) -> Result<Vec<(RowRef, AbilityId)>, Error> {
    let mut rows = Vec::new();
    for &(key, ability) in &tx.governed.resolved {
        let keys = BTreeSet::from([key]);
        for row in touched_rows(&keys, [tx.rows.base(), source])? {
            rows.push((row, ability));
        }
    }
    Ok(rows)
}

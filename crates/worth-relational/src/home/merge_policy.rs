//! What a governed target's policy demands of a merge into it: the
//! approval rules the merge's changes trigger, who authored what it
//! carries, and the recorded approvals of its exact plan. The quorum is
//! decided by the authz merge gate; a rule the merging actor may bypass is
//! dropped only once its quorum is unmet, and recorded as bypassed.

use std::collections::BTreeSet;

use worth_authz::{
    Ability, AbilityId, Audience, AuthorSet, Authorizer, Bypass, FactReader, GateId, QuorumExpr,
    RowRef, RuleId,
};
use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::MergePlanDigest;

use super::merge_gate::touched_rows;
use super::merging::MergeInputs;
use super::Home;
use crate::commit::{DbRoot, Tx};
use crate::constraints::Facts;
use crate::rows::{RowKey, RowSpace, Scope, RESERVED_CLUSTERS};
use crate::schema::{ApprovalDecl, ApprovalTouch, BranchPolicyDecl};
use crate::Error;
use worth_authz::RebacPolicy;
use worth_value::Value;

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
    let mut pending = Vec::new();
    for base in bases {
        pending.extend(
            root.graph
                .exclusive(from, *base)?
                .iter()
                .map(|node| node.id),
        );
    }
    let (mut seen, mut authors) = (BTreeSet::new(), BTreeSet::new());
    while let Some(commit) = pending.pop() {
        if !seen.insert(commit) {
            continue;
        }
        let Some(meta) = &root.commit(commit)?.meta else {
            return Ok(AuthorSet::Unknown);
        };
        authors.insert(meta.actor);
        if let Some(replayed) = meta.replayed_from {
            pending.push(replayed);
            pending.extend(merged_in(root, replayed)?);
        }
    }
    Ok(AuthorSet::Known(authors))
}

/// Every commit the merge commit `commit` brought in from its other parents:
/// what each holds that no merge base with its first parent does. A
/// replayed merge carries their changes, so their authors are its authors.
fn merged_in(root: &DbRoot, commit: CommitId) -> Result<Vec<CommitId>, Error> {
    let node = root.commit(commit)?;
    let mut merged = Vec::new();
    let Some((first, others)) = node.parents.split_first() else {
        return Ok(merged);
    };
    for other in others {
        for base in root.graph.merge_bases(*first, *other)? {
            let exclusive = root.graph.exclusive(*other, base)?;
            merged.extend(exclusive.iter().map(|node| node.id));
        }
    }
    Ok(merged)
}

/// The rules of `policy` a merge writing `keys` triggers, each with its
/// quorum, judged over the target head and source rows of `sides`.
pub(crate) fn triggered<'p>(
    policy: &'p BranchPolicyDecl,
    keys: &BTreeSet<RowKey>,
    touched: &[RowRef],
    sides: [&RowSpace; 2],
) -> Result<Vec<&'p ApprovalDecl>, Error> {
    let mut rules = Vec::new();
    for rule in policy.approvals() {
        if triggers(rule.touch(), keys, touched, sides)? {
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
        ApprovalTouch::Table(table) => keys.iter().any(|key| key.entity().table() == table),
        ApprovalTouch::Scope(scope) => touched.iter().any(|row| row.scope() == scope),
        ApprovalTouch::Field { aspect, field } => {
            let index = usize::try_from(field).unwrap_or(usize::MAX);
            // A user aspect's row, positional by its schema: no system row.
            let value = |rows: &RowSpace, key: &RowKey| -> Result<_, Error> {
                Ok(rows.get(key)?.and_then(|row| field_at(row.cell(), index)))
            };
            let mut changed = false;
            for key in keys.iter().filter(|key| key.aspect() == aspect) {
                if value(head, key)? != value(source, key)? {
                    changed = true;
                    break;
                }
            }
            changed
        }
    })
}

/// Decides `rules`' quorums through `admit`, which judges a merge demanding
/// exactly the quorums it is given; each rule whose quorum is unmet and
/// which `actor` holds its bypass ability for on the target is dropped and
/// recorded, and the merge judged again without it.
pub(super) fn with_bypass<A>(
    rules: &[&ApprovalDecl],
    (facts, policy, actor): (&dyn FactReader, &RebacPolicy, Audience),
    mut admit: impl FnMut(&[(RuleId, QuorumExpr)]) -> Result<A, Error>,
) -> Result<(A, Vec<GateId>), Error> {
    let mut demanded: Vec<_> = rules
        .iter()
        .map(|rule| (rule.id(), rule.quorum()))
        .collect();
    let mut bypassed = Vec::new();
    loop {
        let unmet = match admit(&demanded) {
            Ok(admitted) => return Ok((admitted, bypassed)),
            Err(Error::Authz(worth_authz::Error::QuorumUnmet { rule, .. })) => rule,
            Err(error) => return Err(error),
        };
        let bypass = rules
            .iter()
            .find(|decl| decl.id() == unmet)
            .map_or(Bypass::Never, |decl| decl.bypass());
        let Bypass::By(ability) = bypass else {
            return Err(worth_authz::Error::QuorumUnmet {
                branch: actor.branch(),
                rule: unmet,
            }
            .into());
        };
        let access = Authorizer::new(facts, policy).access(actor)?;
        if !access
            .check_branch(Ability::Custom(ability), actor.branch())
            .is_allowed()
        {
            return Err(worth_authz::Error::QuorumUnmet {
                branch: actor.branch(),
                rule: unmet,
            }
            .into());
        }
        demanded.retain(|(rule, _)| *rule != unmet);
        bypassed.push(GateId::new(unmet.get()));
    }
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
                    .is_ok_and(|decl| !decl.manual_fields().is_empty())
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
        let touched = touched_rows(keys, sides)?;
        Ok(!triggered(policy, keys, &touched, sides)?.is_empty())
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

/// Field `index` of a fields aspect's row.
fn field_at(fields: &[Value], index: usize) -> Option<Value> {
    fields.get(index).cloned()
}

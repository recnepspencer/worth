//! What governs an undo or a redo: a ref move that makes no commit, decided
//! under the writer lock on the root it publishes over. Bound to a
//! principal, it is admitted exactly as that principal's direct write of
//! every row the commits it passes wrote would be — the branch's
//! protection included — and, whoever moves it, every gate of the branch's
//! policy must hold over the head it moves to, with no bypass: a move that
//! makes no commit has nowhere to record one.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::{Ability, Audience, BranchAuthorization, WriteRequest};
use worth_id::{BranchId, CommitId};

use super::merge_touches::{Changes, Writes};
use super::Home;
use crate::Error;
use worth_relational::is_lineage_row;
use worth_relational::DbRoot;
use worth_relational::{only_holder_scopes, CommitNode};
use worth_relational::{Facts, Reader};
use worth_relational::{GateLanding, RefMove, Schema};

#[derive(Clone, Copy)]
pub(super) enum Direction {
    Undo,
    Redo,
}

/// Judge each step of a group against its own parent. A move writes both
/// placements, even an intermediate one. Only an actual naming change
/// also touches the prior and new holders.
fn rewind_touches(
    schema: &Schema,
    root: &DbRoot,
    passed: &[Arc<CommitNode>],
    direction: Direction,
) -> Result<Writes, Error> {
    let mut writes = Writes::default();
    for node in passed {
        let Some(&parent) = node.parents.first() else {
            return Err(Error::Corrupt("rewind parent"));
        };
        let parent = root.commit(parent)?;
        let before = &parent.snapshot.rows;
        let after = &node.snapshot.rows;
        let mut keys = BTreeSet::new();
        for write in node.writes.load()?.iter() {
            // The landing moved only its clock: no value comes or goes.
            if write.restamped {
                continue;
            }
            if !schema.needs_admission(&write.key, write.phase == worth_relational::AUTHORED)? {
                continue;
            }
            if is_lineage_row(&write.key)
                && let Some(prior) = before.get(&write.key)?
                && {
                    let now = after.get(&write.key)?;
                    only_holder_scopes(Some(prior.cell()), now.as_ref().map(|a| a.cell()))?
                }
            {
                continue;
            }
            keys.insert(write.key);
        }
        // Undo of a delete reattaches links and requires both endpoints.
        let sides = match direction {
            Direction::Undo => [after, before],
            Direction::Redo => [before, after],
        };
        let judged = Changes::between(sides).authority_keys(schema, &keys)?;
        writes.include(schema, &judged, sides)?;
    }
    Ok(writes)
}

impl Home {
    /// Admits moving `branch` past `passed` to `to` on `root`, for `by`
    /// when bound to a principal.
    pub(super) fn rewind_admits(
        &self,
        root: &DbRoot,
        (branch, by): (BranchId, Option<Reader>),
        direction: Direction,
        (passed, to): (&[Arc<CommitNode>], CommitId),
        limits: &mut worth_relational::Validity,
    ) -> Result<(), Error> {
        let reference = root.reference(branch)?;
        let head = &root.head(branch)?.snapshot.rows;
        let facts = Facts::new(&root.home_rows, head);
        let schema = &self.shared.schema;
        let protection = schema.enforced(facts.protection(branch, reference.sharing.protection()));
        let mut admitted_at = None;
        limits.publication = Some((branch, by.map(Reader::principal)));
        let admitted = match by {
            None => Ok(()),
            Some(actor) => {
                let writes = rewind_touches(&self.shared.schema, root, passed, direction)?;
                let mut rows = Vec::new();
                let mut linked = BTreeSet::new();
                for (row, rights) in writes.required {
                    let other = rights.without(worth_authz::Rights::NONE.with(Ability::Write));
                    if rights.contains(Ability::Write) {
                        rows.push(row);
                    }
                    if !other.is_empty() {
                        linked.extend(other.iter().map(|ability| (row, ability)));
                    }
                }
                let linked = Vec::from_iter(linked);
                let audience = Audience::new(actor.principal(), branch, self.now()?);
                admitted_at = Some(audience.at());
                limits.grant(root, audience)?;
                BranchAuthorization::all_from(self.shared.schema.policy().clone())
                    .authorize_write(
                        &facts,
                        &WriteRequest::new(audience, protection, &rows).linking(&linked),
                    )
                    .map(|_| ())
            }
        };
        facts.settle()?;
        admitted?;
        let Some(policy) = self.shared.schema.branch_policy(protection.policy())? else {
            return Ok(());
        };
        if policy.gates().is_empty() {
            return Ok(());
        }
        let landing = GateLanding {
            now: match admitted_at {
                Some(at) => at,
                None => self.now()?,
            },
            target: branch,
            movement: RefMove::Rewind,
            actor: by.map(Reader::principal),
            source_head: None,
            bases: Vec::new(),
            edits: Default::default(),
        };
        self.ref_gates(
            root,
            policy,
            landing,
            &root.commit(to)?.snapshot,
            (None, by.and_then(Reader::purpose)),
            limits,
        )
    }
}

//! What governs an undo or a redo: a ref move that makes no commit, decided
//! under the writer lock on the root it publishes over. Bound to a
//! principal, it is admitted exactly as that principal's direct write of
//! every row the commits it passes wrote would be — the branch's
//! protection included — and, whoever moves it, every gate of the branch's
//! policy must hold over the head it moves to, with no bypass: a move that
//! makes no commit has nowhere to record one.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::{Ability, Audience, BranchAuthorization, RowRef, WriteRequest};
use worth_id::{BranchId, CommitId, EntityId};

use super::merge_gate::touches;
use super::Home;
use crate::commit::DbRoot;
use crate::constraints::{require_gates, Facts};
use crate::git::{only_holder_scopes, CommitNode};
use crate::naming::is_lineage_row;
use crate::schema::{GateLanding, RefMove};
use crate::Error;

/// Judge each step of a group against its own parent. A move writes both
/// placements, even an intermediate one. Only an actual naming change
/// also touches the prior and new holders.
fn rewind_touches(
    root: &DbRoot,
    passed: &[Arc<CommitNode>],
) -> Result<(Vec<RowRef>, BTreeSet<RowRef>), Error> {
    let mut rows = BTreeSet::new();
    let mut holders = BTreeSet::new();
    for node in passed {
        let Some(&parent) = node.parents.first() else {
            return Err(Error::Corrupt("rewind parent"));
        };
        let parent = root.commit(parent)?;
        let before = &parent.snapshot.rows;
        let after = &node.snapshot.rows;
        let mut keys = BTreeSet::new();
        for write in node.writes.load()?.iter() {
            if is_lineage_row(&write.key)
                && let Some(prior) = before.get(&write.key)?
                && write.after.as_ref() != Some(prior.cell())
                && only_holder_scopes(Some(&prior), after.get(&write.key)?.as_ref())?
            {
                continue;
            }
            keys.insert(write.key);
        }
        let (touched, named) = touches(&keys, [before, after])?;
        rows.extend(touched);
        holders.extend(named);
    }
    Ok((rows.into_iter().collect(), holders))
}

impl Home {
    /// Admits moving `branch` past `passed` to `to` on `root`, for `by`
    /// when bound to a principal.
    pub(super) fn rewind_admits(
        &self,
        root: &DbRoot,
        (branch, by): (BranchId, Option<EntityId>),
        (passed, to): (&[Arc<CommitNode>], CommitId),
    ) -> Result<(), Error> {
        let reference = root.reference(branch)?;
        let head = &root.head(branch)?.snapshot.rows;
        let destination = &root.commit(to)?.snapshot.rows;
        let facts = Facts::new(&root.home_rows, head);
        let protection = facts.protection(branch, reference.sharing.protection());
        let admitted = match by {
            None => Ok(()),
            Some(actor) => {
                let (rows, holders) = rewind_touches(root, passed)?;
                let reads: Vec<_> = holders
                    .into_iter()
                    .map(|row| (row, Ability::Read))
                    .collect();
                let audience = Audience::new(actor, branch, self.now()?);
                BranchAuthorization::all_from(self.shared.schema.policy().clone())
                    .authorize_write(
                        &facts,
                        &WriteRequest::new(audience, protection, &rows).linking(&reads),
                    )
                    .map(|_| ())
            }
        };
        facts.settle()?;
        admitted?;
        let Some(policy) = self.shared.schema.branch_policy(protection.policy())? else {
            return Ok(());
        };
        let landing = GateLanding {
            target: branch,
            movement: RefMove::Rewind,
            actor: by,
            source_head: None,
            bases: Vec::new(),
        };
        require_gates(policy, &landing, (head, destination))
    }
}

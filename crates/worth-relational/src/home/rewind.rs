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
use worth_id::{BranchId, CommitId, EntityId};

use super::merge_gate::touches;
use super::Home;
use crate::commit::DbRoot;
use crate::constraints::{require_gates, Facts};
use crate::git::CommitNode;
use crate::schema::{GateLanding, RefMove};
use crate::Error;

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
                let mut keys = BTreeSet::new();
                let mut intermediate = BTreeSet::new();
                for node in passed {
                    for write in node.writes.load()?.iter() {
                        keys.insert(write.key);
                        // A group may introduce and remove a name in
                        // between its two heads.
                        if passed.len() > 1
                            && crate::naming::is_lineage_row(&write.key)
                            && let Some(cell) = &write.after
                        {
                            intermediate.extend(crate::naming::Record::decode(cell)?.holder_rows());
                        }
                    }
                }
                let (rows, holders) = touches(&keys, [head, destination], intermediate)?;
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

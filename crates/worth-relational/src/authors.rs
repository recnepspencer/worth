use crate::commit::DbRoot;
use crate::git::CommitNode;
use crate::Error;
use std::collections::BTreeSet;
use worth_authz::AuthorSet;
use worth_id::{CommitId, EntityId};

/// Who authored every commit `from` holds that no base does: each one's
/// recorded principal, and, for a pick or revert, whoever authored the
/// commit it replays, followed to its origin — a replayed merge commit
/// with every commit it merged in. Unknown when any commit on the way
/// records no principal: who wrote it cannot be told apart from an
/// approver.
pub fn authors_of(root: &DbRoot, from: CommitId, bases: &[CommitId]) -> Result<AuthorSet, Error> {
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

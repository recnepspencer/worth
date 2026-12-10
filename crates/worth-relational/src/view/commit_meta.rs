//! A commit's account through a view: who made it, when and why, as the
//! audience may observe it. An account describes the whole commit, hidden
//! rows' included, so reading one is a branch-wide read granted on the
//! branch itself (enter and read), and the actor is a sensitive field of
//! it, withheld without read-sensitive there. Both are decided by
//! [`RowDisclosure::for_branch`], the one disclosure of a branch record.

use std::sync::Arc;

use worth_authz::{Ability, Authorizer, DisclosedField, FieldPolicy, RowDisclosure, RowShape};
use worth_id::CommitId;
use worth_value::{Timestamp, Value};

use super::ReadView;
use crate::constraints::Facts;
use crate::git::{CommitKind, CommitNode};
use crate::Error;

/// One commit's account as an audience observes it.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisclosedCommit {
    pub commit: CommitId,
    pub kind: CommitKind,
    /// The mainline parent first; a merge's source second.
    pub parents: Vec<CommitId>,
    pub at: Timestamp,
    /// The principal the commit was made for; withheld without
    /// read-sensitive on the branch.
    pub actor: DisclosedField,
    pub summary: String,
}

/// One page of a branch's first-parent history of accounts.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CommitLog {
    /// Newest first.
    pub commits: Vec<DisclosedCommit>,
    /// The last commit the walk passed, when history continues past it.
    pub next: Option<CommitId>,
}

/// The fields of an account: its actor, sensitive.
const ACTOR: usize = 0;

impl ReadView {
    /// The account of the commit this view reads; `None` when it carries
    /// none or the audience may not read its branch.
    pub fn commit_meta(&self) -> Result<Option<DisclosedCommit>, Error> {
        let Some(disclosure) = self.account_disclosure()? else {
            return Ok(None);
        };
        disclosed(&self.selected, &disclosure)
    }

    /// Up to `limit` accounts of this view's first-parent history, newest
    /// first: from the view's commit, or from the parent of `after`, which
    /// must be in the branch's history (otherwise the log is empty). A walk
    /// passes at most `scan` commits without an account. Every commit is
    /// read from this view's one root, so a page never mixes two heads. An
    /// audience that may not read the branch sees an empty log, so neither
    /// tells an unreadable history from an absent one.
    pub fn commit_log(
        &self,
        after: Option<CommitId>,
        limit: usize,
        scan: usize,
    ) -> Result<CommitLog, Error> {
        let Some(disclosure) = self.account_disclosure()? else {
            return Ok(CommitLog::default());
        };
        let mut cursor = match after {
            None => Some(self.selected.clone()),
            Some(after) => match self.root.branch_commit(self.branch, after) {
                Ok(node) => self.first_parent(&node)?,
                Err(Error::UnknownCommit(_)) => None,
                Err(other) => return Err(other),
            },
        };
        let (mut log, mut skipped, mut scanned) = (CommitLog::default(), 0, None);
        while let Some(node) = cursor {
            if log.commits.len() == limit || skipped == scan {
                cursor = Some(node);
                break;
            }
            match disclosed(&node, &disclosure)? {
                Some(account) => log.commits.push(account),
                None => skipped += 1,
            }
            scanned = Some(node.id);
            cursor = self.first_parent(&node)?;
        }
        log.next = cursor.and(scanned);
        Ok(log)
    }

    fn first_parent(&self, node: &CommitNode) -> Result<Option<Arc<CommitNode>>, Error> {
        node.parents
            .first()
            .map(|parent| self.root.commit(*parent))
            .transpose()
    }

    /// How the audience observes this view's branch's accounts, decided at
    /// the head; `None` unless it may enter the branch.
    fn account_disclosure(&self) -> Result<Option<RowDisclosure>, Error> {
        let head = Facts::new(&self.root.home_rows, &self.head.snapshot.rows);
        let decided = (|| {
            let membership = self.root.membership.of(&self.root.home_rows)?;
            let access = Authorizer::new(&head, self.schema.policy())
                .with_membership_closure(membership)
                .access(self.audience)?;
            if !access
                .check_branch(Ability::Enter, self.branch)
                .is_allowed()
            {
                return Ok(None);
            }
            Ok(Some(RowDisclosure::for_branch(
                &access,
                self.branch,
                &shape(),
            )))
        })();
        head.settle()?;
        decided
    }
}

fn shape() -> RowShape {
    RowShape::new([FieldPolicy::Sensitive])
}

/// `node`'s account as `disclosure` shows it.
fn disclosed(
    node: &CommitNode,
    disclosure: &RowDisclosure,
) -> Result<Option<DisclosedCommit>, Error> {
    let Some(meta) = &node.meta else {
        return Ok(None);
    };
    if !disclosure.is_visible() {
        return Ok(None);
    }
    let actor = Value::Entity(meta.actor);
    let actor = disclosure
        .optional_field(ACTOR, FieldPolicy::Sensitive, Some(&actor))?
        .unwrap_or(DisclosedField::Withheld);
    Ok(Some(DisclosedCommit {
        commit: node.id,
        kind: node.kind,
        parents: node.parents.clone(),
        at: meta.at,
        actor,
        summary: meta.summary.clone(),
    }))
}

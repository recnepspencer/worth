//! A commit's account through a view: who made it, when and why, as the audience may observe it.
//! An account describes the whole commit, hidden rows' included, so reading one is a branch-wide
//! read granted on the branch itself (enter and read), and the actor is a sensitive field of it,
//! withheld without read-sensitive there. Both are decided by [`RowDisclosure::for_branch`], the
//! one disclosure of a branch record.

use super::ReadView;
use crate::{
    git::{CommitKind, CommitNode},
    Error,
};
use std::sync::Arc;
use worth_authz::{DisclosedField, FieldPolicy, GateId, RowDisclosure, RowShape};
use worth_id::{CommitId, EntityId};
use worth_value::{Timestamp, Value};

/// One commit's account as an audience observes it.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisclosedCommit {
    pub commit: CommitId,
    pub kind: CommitKind,
    /// The mainline parent first; a merge's source second.
    pub parents: Vec<CommitId>,
    pub at: Timestamp,
    /// The principal the commit was made for; withheld without read-sensitive on the branch.
    pub actor: DisclosedField,
    pub summary: String,
    /// For a pick or revert: the commit it replays.
    pub replayed_from: Option<CommitId>,
    /// The approvers whose recorded approvals a merge counted, each withheld as the actor is.
    pub approvers: Vec<DisclosedField>,
    /// The gates and approval rules the commit's principal bypassed.
    pub bypassed: Vec<GateId>,
    pub signed: Option<[u8; 32]>,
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
    /// Up to `limit` accounts of this view's first-parent history, newest first: from the view's
    /// commit, or from the parent of `after`, which must be in the selected history (otherwise
    /// the log is empty). A walk passes at most `scan` commits without an account. Every commit
    /// is read from this view's one root, so a page never mixes two heads. An audience that may
    /// not read the branch sees an empty log, so neither tells an unreadable history from an
    /// absent one.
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
            None => Some(self.selected.commit().clone()),
            Some(after) => match self.root.commit(after) {
                Ok(node)
                    if after == self.commit()
                        || self.root.graph.advance(self.commit(), after)?.0
                            == worth_merge::MergeAdvance::UpToDate =>
                {
                    self.first_parent(&node)?
                }
                Ok(_) => None,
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
    pub(super) fn first_parent(&self, node: &CommitNode) -> Result<Option<Arc<CommitNode>>, Error> {
        node.parents
            .first()
            .map(|parent| self.root.commit(*parent))
            .transpose()
    }
    /// How the audience observes this view's branch's accounts, decided at
    /// the head; `None` unless it may enter the branch.
    fn account_disclosure(&self) -> Result<Option<RowDisclosure>, Error> {
        self.branch_disclosure(&shape())
    }
}

impl ReadView {
    /// `principals` recorded on the view's branch, each disclosed as an account's actor is (a
    /// sensitive field); none unless the audience may enter the branch.
    pub fn disclosed_principals(
        &self,
        principals: &[EntityId],
    ) -> Result<Vec<DisclosedField>, Error> {
        let Some(disclosure) = self.account_disclosure()? else {
            return Ok(Vec::new());
        };
        let mut shown = Vec::with_capacity(principals.len());
        for principal in principals {
            let principal = Value::Entity(*principal);
            shown.push(disclosure.set_field(ACTOR, FieldPolicy::Sensitive, &principal)?);
        }
        Ok(shown)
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
    let Some(meta) = node.meta.account() else {
        return Ok(None);
    };
    if !disclosure.is_visible() {
        return Ok(None);
    }
    let actor = Value::Entity(meta.actor);
    let actor = disclosure.set_field(ACTOR, FieldPolicy::Sensitive, &actor)?;
    let mut approvers = Vec::with_capacity(meta.approvers.len());
    for approver in &meta.approvers {
        let approver = Value::Entity(*approver);
        approvers.push(disclosure.set_field(ACTOR, FieldPolicy::Sensitive, &approver)?);
    }
    Ok(Some(DisclosedCommit {
        commit: node.id,
        kind: node.kind,
        parents: node.parents.clone(),
        at: meta.at,
        signed: meta
            .signed
            .as_ref()
            .filter(|_| matches!(actor, DisclosedField::Value(_)))
            .map(|a| a.digest),
        actor,
        summary: meta.summary.clone(),
        replayed_from: meta.replayed_from,
        approvers,
        bypassed: meta.bypassed.clone(),
    }))
}

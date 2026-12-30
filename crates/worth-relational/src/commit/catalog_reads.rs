//! What a transaction relied on of the branch catalog, which no row read
//! records: that a branch it governs still exists, and which branches the
//! home held when it listed them. The fence checks both again on the root
//! it publishes onto, so a branch deleted or forked meanwhile reruns the
//! transaction on the catalog that change left.

use std::collections::BTreeSet;

use worth_id::BranchId;

use crate::git::{BranchRef, Sharing};
use crate::rows::BranchCatalog;
use crate::{ConflictReason, Error};

/// The branch catalog facts one transaction decided on.
#[derive(Clone, Debug, Default)]
pub(crate) struct CatalogReads {
    /// Branches it relied on existing.
    present: BTreeSet<BranchId>,
    heads: BTreeSet<(BranchId, worth_id::CommitId)>,
    /// Both heads the action judged must still be current at publication.
    pub(super) approved_heads: Option<[(BranchId, worth_id::CommitId); 2]>,
    /// Every branch, with its sharing, as it listed them.
    listed: Option<Vec<(BranchId, Sharing)>>,
}

impl CatalogReads {
    pub(crate) fn rely_on_head(&mut self, branch: BranchId, head: worth_id::CommitId) {
        self.heads.insert((branch, head));
    }

    /// Relies on `branch` existing in `catalog` from now to publication.
    pub(crate) fn rely_on<'c>(
        &mut self,
        catalog: &'c BranchCatalog<BranchRef>,
        branch: BranchId,
    ) -> Result<&'c BranchRef, Error> {
        let reference = catalog.get(&branch).ok_or(Error::UnknownBranch(branch))?;
        self.present.insert(branch);
        Ok(reference)
    }

    /// Every branch of `catalog`, in branch order, relied on as the whole
    /// catalog from now to publication.
    pub(crate) fn list(&mut self, catalog: &BranchCatalog<BranchRef>) -> Vec<BranchId> {
        let listed = listing(catalog);
        let branches = listed.iter().map(|&(branch, _)| branch).collect();
        self.listed = Some(listed);
        branches
    }

    /// Refuses, as a read that changed, when `now` lost a branch relied
    /// on or lists other branches than were listed.
    pub(crate) fn hold(&self, now: &BranchCatalog<BranchRef>) -> Result<(), Error> {
        let changed = Error::Conflict(ConflictReason::ReadSetChanged);
        if self.approved_heads.is_some_and(|heads| {
            heads.into_iter().any(|(branch, head)| {
                now.get(&branch)
                    .is_none_or(|reference| reference.head != head)
            })
        }) {
            return Err(Error::MergePlanChanged);
        }
        if self
            .heads
            .iter()
            .any(|(branch, head)| now.get(branch).is_none_or(|r| r.head != *head))
        {
            return Err(changed);
        }
        if !self.present.iter().all(|branch| now.contains_key(branch)) {
            return Err(changed);
        }
        match &self.listed {
            Some(listed) if *listed != listing(now) => Err(changed),
            _ => Ok(()),
        }
    }
}

fn listing(catalog: &BranchCatalog<BranchRef>) -> Vec<(BranchId, Sharing)> {
    let mut listed: Vec<_> = (catalog.values())
        .map(|reference| (reference.id, reference.sharing))
        .collect();
    listed.sort_unstable_by_key(|&(branch, _)| branch);
    listed
}

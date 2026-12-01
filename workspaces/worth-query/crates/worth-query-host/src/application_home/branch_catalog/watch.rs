//! Reading a Home's branch audit, and watching its branch catalog change.
//!
//! The watch reads the same durable records the audit trail is made of, from
//! the position it started at, in the order they were recorded: of what the
//! trail holds, nothing is delivered twice or skipped. A change whose audit
//! record could not be written is in neither, the change itself standing; one
//! whose write's fate was unknown is delivered once a later write settles it.
//! Waiting blocks on the custody's own notification, so a watcher never polls.

use std::sync::Arc;
use std::time::Duration;

use worth_store_application::{HomeBranchAudit, HomeBranchCustody};

use super::decision::operate;
use super::{BranchAbility, BranchAuditOperation, BranchDenial, ProductRevision};
use crate::application_home::environment_fork::SessionBranches;
use crate::audit::WorthQueryBranchAuditEntry;
use crate::program::InstallableProgram;

/// No more than this many entries are read at once.
pub const BRANCH_AUDIT_PAGE_MAXIMUM: usize = 256;

/// A change to a Home's branch catalog.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BranchCatalogEvent {
    BranchCreated {
        branch: String,
        revision: ProductRevision,
    },
    BranchDeleted {
        branch: String,
    },
    Tagged {
        tag: String,
        revision: ProductRevision,
    },
    /// A merge, approval or promotion landed on the branch.
    MergeLanded {
        branch: String,
        revision: ProductRevision,
    },
    /// A pick, a revert or a fast-forward moved the branch's head.
    HeadMoved {
        branch: String,
        revision: ProductRevision,
    },
}

/// The catalog changes since the watch started, in the order they settled.
pub struct BranchCatalogWatch {
    custody: Arc<HomeBranchCustody>,
    seen: usize,
}

impl BranchCatalogWatch {
    /// The next change, waiting at most `timeout` for one to settle.
    pub fn next_event(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<BranchCatalogEvent>, BranchDenial> {
        loop {
            let recorded = self.custody.wait_for_audit(self.seen, timeout)?;
            if recorded <= self.seen {
                return Ok(None);
            }
            let next = self.custody.audit_after(self.seen, 1)?;
            self.seen += next.len();
            if let Some(event) = next.first().and_then(event_of) {
                return Ok(Some(event));
            }
        }
    }
}

fn event_of(audit: &HomeBranchAudit) -> Option<BranchCatalogEvent> {
    if audit.refusal.is_some() {
        return None;
    }
    let branch = audit.branch.clone();
    let revision = audit.revision.map(ProductRevision);
    use BranchAuditOperation as Operation;
    Some(
        match (BranchAuditOperation::of_code(&audit.operation)?, revision) {
            (Operation::CreateBranch, Some(revision)) => {
                BranchCatalogEvent::BranchCreated { branch, revision }
            }
            (Operation::DeleteBranch, _) => BranchCatalogEvent::BranchDeleted { branch },
            (Operation::TagFrontier, Some(revision)) => BranchCatalogEvent::Tagged {
                tag: branch,
                revision,
            },
            (
                Operation::Merge | Operation::ApproveMerge | Operation::PromoteFromFork,
                Some(revision),
            ) => BranchCatalogEvent::MergeLanded { branch, revision },
            (
                Operation::CherryPick | Operation::RevertCommit | Operation::FastForward,
                Some(revision),
            ) => BranchCatalogEvent::HeadMoved { branch, revision },
            _ => return None,
        },
    )
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Watch the catalog from now on. Needs the ability to read branches.
    pub fn watch_catalog(&self) -> Result<BranchCatalogWatch, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let custody = Arc::clone(operation.custody());
            let seen = custody.audit_len()?;
            Ok(BranchCatalogWatch { custody, seen })
        })
    }

    /// The audit entries past the sequence `after`, from the first where it is
    /// none, at most `limit` of them. Needs the ability to read branches.
    pub fn audit_log(
        &self,
        after: Option<u64>,
        limit: usize,
    ) -> Result<Vec<WorthQueryBranchAuditEntry>, BranchDenial> {
        operate(self.session, |operation| {
            operation.require(BranchAbility::ReadBranches)?;
            let first = after.map_or(0, |after| after.saturating_add(1));
            let start = usize::try_from(first).unwrap_or(usize::MAX);
            let limit = limit.min(BRANCH_AUDIT_PAGE_MAXIMUM);
            let page = operation.custody().audit_after(start, limit)?;
            Ok((page.into_iter().enumerate())
                .map(|(offset, audit)| WorthQueryBranchAuditEntry {
                    sequence: first + offset as u64,
                    issuer: audit.principal.issuer().to_owned(),
                    subject: audit.principal.subject().to_owned(),
                    operation: BranchAuditOperation::of_code(&audit.operation),
                    branch: audit.branch,
                    revision: audit.revision,
                    refusal: audit.refusal,
                })
                .collect())
        })
    }
}

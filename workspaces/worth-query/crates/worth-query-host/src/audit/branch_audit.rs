//! The principal-attributed audit trail of a Home's branch operations.
//!
//! Every branch create, delete, merge, pick, revert, tag, proposal, approval
//! and promotion records one entry as it settles or is refused, in the Home's
//! durable branch custody. A Directory Home keeps the trail across reopen.

pub use crate::application_home::branch_catalog::BranchAuditOperation;

/// One branch operation, as the Home recorded it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryBranchAuditEntry {
    pub(crate) sequence: u64,
    pub(crate) issuer: String,
    pub(crate) subject: String,
    pub(crate) operation: Option<BranchAuditOperation>,
    pub(crate) branch: String,
    pub(crate) revision: Option<u64>,
    pub(crate) refusal: Option<String>,
}

impl WorthQueryBranchAuditEntry {
    /// Its position in the trail, from zero.
    pub const fn sequence(&self) -> u64 {
        self.sequence
    }

    /// Who acted: the principal's issuer and subject.
    pub fn principal(&self) -> (&str, &str) {
        (&self.issuer, &self.subject)
    }

    /// None of an operation this program does not name.
    pub const fn operation(&self) -> Option<BranchAuditOperation> {
        self.operation
    }

    /// The branch or tag it acted on, by name.
    pub fn branch(&self) -> &str {
        &self.branch
    }

    /// The revision a settled operation reached, where it moved one.
    pub const fn revision(&self) -> Option<u64> {
        self.revision
    }

    /// The structured code of a refusal. None of a settled operation.
    pub fn refusal_code(&self) -> Option<&str> {
        self.refusal.as_deref()
    }
}

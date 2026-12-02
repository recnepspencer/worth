//! An authenticated Bank principal's session on the Home that holds its branches.
use bank_domain::schema::BankSchema;
use worth_query_host::facade::{
    WorthQueryHostSession, WorthQueryRefusalCategory, WorthQueryRefusalSummary,
    WorthQueryUserFacingRefusal,
};

use crate::identity_runtime::BankApplicationCustody;
use crate::{BankApplication, BankAuthenticatedPrincipal, BankIdentityRuntime};

/// Branches belong to a Home. An installation built only in memory, without
/// one, has none to read or move.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BankBranchingUnavailable;

impl std::fmt::Display for BankBranchingUnavailable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("This Bank installation has no Home to hold branches.")
    }
}

impl std::error::Error for BankBranchingUnavailable {}

impl WorthQueryUserFacingRefusal for BankBranchingUnavailable {
    fn user_summary(&self) -> WorthQueryRefusalSummary {
        WorthQueryRefusalSummary::with_message(
            WorthQueryRefusalCategory::Unsupported,
            "This ledger keeps no branches.",
        )
    }
}

impl BankIdentityRuntime {
    /// A session of `principal` on this installation's Home, serving its active
    /// branch. Every branch operation asks the principal's own abilities.
    pub fn branch_session<'home>(
        &'home self,
        principal: &BankAuthenticatedPrincipal,
    ) -> Result<WorthQueryHostSession<'home, BankSchema, BankApplication>, BankBranchingUnavailable>
    {
        match self.custody() {
            BankApplicationCustody::Home(home) => Ok(home.session(principal.external())),
            BankApplicationCustody::Memory(_) => Err(BankBranchingUnavailable),
        }
    }
}

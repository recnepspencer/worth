//! The Auth tab: who the session is, the six branch abilities it holds and
//! the program's declared authorization topology with each ability's
//! compiled plan, and the authorization work the kept transactions did.
//! Per-entity disclosure comes from the Data capture's probe of the same
//! snapshot.
use std::time::SystemTime;

use worth_query_host::facade::branches::{BranchCapabilitySummary, BranchDenial};
use worth_query_host::facade::diagnostics::{AuthorizationCatalog, SchemaCatalog};
use worth_query_host::{InstallableProgram, Session};

use super::branches::format_denial;
use super::ledger::AuthorizationWork;

#[derive(Clone, Debug)]
pub struct AuthView {
    pub issuer: String,
    pub subject: String,
    pub audience: String,
    pub method: String,
    pub expires_at: SystemTime,
    pub expired: bool,
    pub capabilities: Result<BranchCapabilitySummary, String>,
    pub catalog: AuthorizationCatalog,
    /// Authorization work across the kept transactions, by evaluating
    /// owner; none when the session cannot read the whole product.
    pub observed: Option<Vec<AuthorizationWork>>,
}

impl AuthView {
    /// The six abilities with whether the principal holds each.
    pub fn ability_chips(&self) -> Vec<(&'static str, bool)> {
        let caps = self.capabilities.as_ref().ok().copied().unwrap_or_default();
        vec![
            ("ReadBranches", caps.read_branches),
            ("CreateBranch", caps.create_branch),
            ("DeleteBranch", caps.delete_branch),
            ("TagFrontier", caps.tag_frontier),
            ("Merge", caps.merge),
            ("AdministerProtection", caps.administer_branch_protection),
        ]
    }
}

pub(crate) fn capture<P: InstallableProgram>(
    session: &Session<'_, P>,
    schema: &SchemaCatalog,
    capabilities: Result<BranchCapabilitySummary, BranchDenial>,
    observed: Option<Vec<AuthorizationWork>>,
) -> AuthView {
    let principal = session.principal();
    let identity = principal.identity();
    AuthView {
        issuer: identity.issuer().to_owned(),
        subject: identity.subject().to_owned(),
        audience: principal.audience().as_str().to_owned(),
        method: principal.method().as_str().to_owned(),
        expires_at: principal.expires_at(),
        expired: principal.is_expired(),
        capabilities: capabilities.map_err(format_denial),
        catalog: schema.authorization.clone(),
        observed,
    }
}

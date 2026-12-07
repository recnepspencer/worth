//! Principals read cross-branch results only through the global session,
//! which checks the projection's declared ability first:
//!
//! ```
//! use worth_query_decl::facade::cross_branch_projection::WorthCrossBranchProjectionSpec;
//! use worth_query_host::facade::application_invariants::WorthQueryCrossBranchProjection;
//! use worth_query_host::{InstallableProgram, Session};
//! fn read<P, Proj>(
//!     session: &Session<'_, P>,
//!     projection: &WorthQueryCrossBranchProjection<Proj>,
//!     key: &Proj::Key,
//! ) -> Option<usize>
//! where
//!     P: InstallableProgram,
//!     Proj: WorthCrossBranchProjectionSpec<Schema = P::Schema>,
//!     Proj::Output: Send,
//! {
//!     let read = session.global().cross_branch(projection, key).ok()?;
//!     Some(read.referenced_by)
//! }
//! ```
//!
//! The installed projection exposes no read an application can call around it:
//!
//! ```compile_fail,E0599
//! use worth_query_decl::facade::cross_branch_projection::WorthCrossBranchProjectionSpec;
//! use worth_query_host::facade::application_invariants::WorthQueryCrossBranchProjection;
//! fn leak<Proj: WorthCrossBranchProjectionSpec>(
//!     projection: &WorthQueryCrossBranchProjection<Proj>,
//!     key: &Proj::Key,
//! ) -> usize {
//!     projection.read_key(key).unwrap().referenced_by
//! }
//! ```
use super::*;
use worth_query_declaration::facade::cross_branch_projection::WorthCrossBranchProjectionSpec;
use worth_query_execution::facade::application_invariants::{
    CrossBranchKeyResult, WorthQueryCrossBranchProjection,
};

impl<S: ApplicationSchema, P> SessionGlobal<'_, '_, S, P> {
    /// Reads `projection`'s Home-wide result for `key`: the live branches
    /// referencing it and its reduced output. The session's principal, and
    /// every forker of its environment, must hold the projection's declared
    /// ability on the global record whose key field holds `key`; otherwise
    /// the read refuses with `CrossBranchDisclosureDenied`, identically
    /// whether or not any branch references the key.
    pub fn cross_branch<Proj>(
        &self,
        projection: &WorthQueryCrossBranchProjection<Proj>,
        key: &Proj::Key,
    ) -> Result<CrossBranchKeyResult<Proj::Output>, SessionGlobalDenial>
    where
        Proj: WorthCrossBranchProjectionSpec<Schema = S>,
        Proj::Output: Send,
    {
        use SessionGlobalDenial as Denial;
        let app = self.app()?;
        let principal = self.session.call_principal();
        let environment = self.environment(&principal)?;
        let forkers = environment
            .as_ref()
            .map_or(&[][..], |environment| environment.forkers());
        let scope = self.session.fresh_scope();
        self.session
            .with_funded_advancement(&scope, |phase| {
                let request = phase
                    .checked_execution_request_for(
                        self.session.home.graph_runtime().product_runtime(),
                    )
                    .map_err(Denial::Advancement)?;
                app.disclose_cross_branch(&request, &principal, forkers, projection, key)
                    .map_err(Denial::from)
            })
            .map_err(Denial::Advancement)?
    }
}

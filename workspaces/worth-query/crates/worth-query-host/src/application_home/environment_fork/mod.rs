//! Whole-Home copy-on-write forks and their isolation.
//!
//! A fork is an environment of its own inside its Home's storage: one product
//! branch, one root pin and one durable record of what it may reach. Everything
//! that could leave it is decided by that record, so a handle, a worker or a
//! reopened Home decides the same way.
//!
//! The fork step of `docs/dx-reference/semantic_git_agent.rs`, on these types:
//!
//! ```
//! use worth_query_host::facade::admission::authenticated_principal::{
//!     WorthQueryAuthenticatedExternalPrincipal as Principal, WorthQueryRequestScope,
//! };
//! use worth_query_host::{facade::forks::*, InstallableProgram, Session};
//!
//! fn try_migration<P, Next>(
//!     agent: &Session<'_, P>,
//!     principal: &Principal<P::Schema>,
//!     scope: &WorthQueryRequestScope,
//!     plan: MigrationPlan<P, Next>,
//! ) -> Result<MigrationPlanDigest, ForkDenial>
//! where
//!     P: InstallableProgram<Schema: Send + Sync> + Send + Sync + 'static,
//!     Next: RosteredSuccessor<P>,
//! {
//!     let auth = AuthContext::new(principal, scope);
//!     let sandbox: Fork<P, Sandboxed, Promotable> = agent.branches().fork_environment(
//!         ForkSpec::sandbox("agent/test-migration-42")
//!             .origin(ForkOrigin::LiveHead)
//!             .clock_frozen_at_origin()
//!             .outbound(OutboundPosture::Captured)
//!             .lease(BranchLease::hours(4)),
//!     )?;
//!     let session = sandbox.session(principal, scope)?;
//!     let _captured = sandbox.captured_outbound(&session)?;
//!     drop(session); // It borrows the fork that is consumed next.
//!     match sandbox.into_dry_run::<Next>(&auth, plan) {
//!         Ok((successor, report)) => {
//!             successor.discard(&auth).map_err(|(_fork, denial)| denial)?;
//!             Ok(report.plan_digest)
//!         }
//!         Err((unchanged, denial)) => {
//!             if let Some(unchanged) = unchanged {
//!                 let _ = unchanged.discard(&auth);
//!             }
//!             Err(denial)
//!         }
//!     }
//! }
//! ```

pub(in crate::application_home) mod authorization;
mod captured;
mod clock;
mod creation;
mod denial;
mod discard;
mod dry_run;
mod environments;
mod fork;
mod maintenance;
mod memory;
mod original_recovery;
mod session_branches;
mod spec;
mod typestate;

pub use authorization::{AuthContext, ForkAbility, ForkAuthorization};
pub use captured::CapturedOutbound;
pub use clock::ForkClock;
pub use denial::ForkDenial;
pub use dry_run::{
    DryRunOutcome, MigrationDryRunReport, MigrationPlan, MigrationPlanDigest, RosteredSuccessor,
};
pub use fork::{Fork, ForkSession};
pub use maintenance::ForkMaintenance;
pub use session_branches::SessionBranches;
pub use spec::{BranchLease, ForkOrigin, ForkSpec, LiveForkPrincipalPolicy};
pub use typestate::{DryRunOnly, ForkPosture, Live, Promotable, Sandboxed};
pub use worth_foundational::facade::{EnvironmentPosture, ForkPrincipalPolicy, OutboundPosture};
pub use worth_query_execution::facade::application_home_integration::WorthQueryBranchOutboundEffect;
pub use worth_query_publication::facade::host_integration::{
    WorthQueryExpiredForkOriginal, WorthQueryExpiredForkOriginalAdvance,
    WorthQueryExpiredForkOriginalClose, WorthQueryExpiredForkOriginalSettlement,
};

pub(in crate::application_home) use creation::maintenance_time;
pub(in crate::application_home) use environments::origin_branch;
pub(crate) use environments::EnvironmentForks;

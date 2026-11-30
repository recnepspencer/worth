//! Transitions the target signatures refuse to compile, each beside the
//! nearest one they allow. The shipped forks fence theirs in
//! `worth-query-host`, `environment_fork`.
//!
//! Only a sealed merge session submits a proposal.
//!
//! ```
//! use semantic_git_contract::*;
//! fn submit<P: InstallableProgram>(
//!     session: MergeSession<P::Schema, Open>,
//!     agent: &Session<'_, P>,
//! ) -> Result<MergeProposal<P::Schema>, MergeDenial> {
//!     session.seal(agent)?.submit_proposal(agent)
//! }
//! ```
//!
//! ```compile_fail,E0599
//! use semantic_git_contract::*;
//! fn submit<P: InstallableProgram>(
//!     session: MergeSession<P::Schema, Open>,
//!     agent: &Session<'_, P>,
//! ) -> Result<MergeProposal<P::Schema>, MergeDenial> {
//!     session.submit_proposal(agent)
//! }
//! ```
//!
//! A dry run cannot be promoted, even into a Home of its own program.
//!
//! ```
//! use semantic_git_contract::*;
//! fn promote<P: InstallableProgram>(
//!     approver: &Session<'_, P>,
//!     fork: &Fork<P, Sandboxed, Promotable>,
//!     expected: ProductRevision,
//!     key: PromotionKey,
//! ) {
//!     let main = ProductName::main();
//!     let options = MergeOptions::default();
//!     let _ = approver.branches().promote_from_fork(fork, &main, expected, options, key);
//! }
//! ```
//!
//! ```compile_fail,E0308
//! use semantic_git_contract::*;
//! fn promote<P: InstallableProgram>(
//!     approver: &Session<'_, P>,
//!     fork: &Fork<P, Sandboxed, DryRunOnly>,
//!     expected: ProductRevision,
//!     key: PromotionKey,
//! ) {
//!     let main = ProductName::main();
//!     let options = MergeOptions::default();
//!     let _ = approver.branches().promote_from_fork(fork, &main, expected, options, key);
//! }
//! ```

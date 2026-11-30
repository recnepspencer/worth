//! Transitions the target signatures refuse to compile, each beside the
//! nearest one they allow.
//!
//! A sandbox may impersonate a principal. A live fork may not.
//!
//! ```
//! use semantic_git_contract::{ForkPrincipalPolicy, ForkSpec};
//! let _ = ForkSpec::sandbox("drill").principals(ForkPrincipalPolicy::ImpersonateInSandbox);
//! ```
//!
//! ```compile_fail,E0308
//! use semantic_git_contract::{ForkPrincipalPolicy, ForkSpec};
//! let _ = ForkSpec::live("drill").principals(ForkPrincipalPolicy::ImpersonateInSandbox);
//! ```
//!
//! Captured payloads and the fork clock exist only inside a sandbox.
//!
//! ```
//! use semantic_git_contract::{Fork, InstallableProgram, Sandboxed, Session};
//! fn captured<P: InstallableProgram>(fork: &Fork<P, Sandboxed>, session: &Session<'_, P>) {
//!     let _ = fork.captured_outbound(session);
//!     let _ = fork.clock();
//! }
//! ```
//!
//! ```compile_fail,E0599
//! use semantic_git_contract::{Fork, InstallableProgram, Live, Session};
//! fn captured<P: InstallableProgram>(fork: &Fork<P, Live>, session: &Session<'_, P>) {
//!     let _ = fork.captured_outbound(session);
//! }
//! ```
//!
//! ```compile_fail,E0599
//! use semantic_git_contract::{Home, InstallableProgram};
//! fn clock<P: InstallableProgram>(home: &Home<P>) {
//!     let _ = home.clock();
//! }
//! ```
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
//! A discarded fork is gone.
//!
//! ```
//! use semantic_git_contract::{AuthContext, Fork, InstallableProgram, Sandboxed};
//! fn once<P: InstallableProgram>(fork: Fork<P, Sandboxed>, auth: &AuthContext) {
//!     let _ = fork.discard(auth);
//! }
//! ```
//!
//! ```compile_fail,E0382
//! use semantic_git_contract::{AuthContext, Fork, InstallableProgram, Sandboxed};
//! fn twice<P: InstallableProgram>(fork: Fork<P, Sandboxed>, auth: &AuthContext) {
//!     let _ = fork.discard(auth);
//!     let _ = fork.discard(auth);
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

//! Merge authority issued by its owners.
//!
//! A merge scope is narrowed to a principal's ReBAC reach only by the
//! admission that issued it, a recomputation plan names only the outputs the
//! settlement found affected, and an approved emergency elevation is the one
//! commit Query made of it.
//!
//! ```no_run
//! use worth_query_execution::facade::application_home_integration::{
//!     WorthQueryAdmittedDisclosure, WorthQueryAffectedOutput, WorthQueryTouchedSubjects,
//! };
//! use worth_query_execution::facade::primary_graph::WorthQueryApprovedElevation;
//!
//! fn within_reach(
//!     admitted: WorthQueryAdmittedDisclosure,
//!     touched: &WorthQueryTouchedSubjects,
//!     reached: &[bool],
//! ) -> bool {
//!     admitted.beyond_reach(touched, reached).is_whole()
//! }
//! fn planned(output: &WorthQueryAffectedOutput) -> usize {
//!     output.family()
//! }
//! fn approved(elevation: &WorthQueryApprovedElevation) -> bool {
//!     elevation.commits_share_branch()
//! }
//! ```
//!
//! A scope cannot be built around a projection the admission never issued.
//!
//! ```compile_fail,E0451
//! use worth_query_execution::facade::application_home_integration::WorthQueryAdmittedDisclosure;
//! let _ = WorthQueryAdmittedDisclosure { 0: todo!() };
//! ```
//!
//! ```compile_fail,E0599
//! use worth_query_execution::facade::application_home_integration::WorthQueryAdmittedDisclosure;
//! let _ = WorthQueryAdmittedDisclosure::default();
//! ```
//!
//! A recomputation plan cannot name an output the settlement did not select.
//!
//! ```compile_fail,E0451
//! use worth_foundational::facade::AspectValue;
//! use worth_query_execution::facade::application_home_integration::WorthQueryAffectedOutput;
//! fn plan(key: AspectValue) -> WorthQueryAffectedOutput {
//!     WorthQueryAffectedOutput { family: 0, key }
//! }
//! ```
//!
//! ```compile_fail,E0599
//! use worth_query_execution::facade::application_home_integration::WorthQueryAffectedOutput;
//! let _ = WorthQueryAffectedOutput::default();
//! ```
//!
//! An emergency elevation's approval is neither assembled outside Query nor
//! copied to outlive the commit that approved it.
//!
//! ```compile_fail,E0451
//! use worth_query_execution::facade::primary_graph::WorthQueryApprovedElevation;
//! let _ = WorthQueryApprovedElevation { binding: todo!(), approval_commit: todo!() };
//! ```
//!
//! ```compile_fail,E0599
//! use worth_query_execution::facade::primary_graph::WorthQueryApprovedElevation;
//! fn persist(elevation: WorthQueryApprovedElevation) -> [WorthQueryApprovedElevation; 2] {
//!     [elevation.clone(), elevation]
//! }
//! ```

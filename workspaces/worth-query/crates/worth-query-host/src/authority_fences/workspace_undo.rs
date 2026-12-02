//! Undo and redo belong to a branch session.
//!
//! ```
//! use worth_query_host::{Home, InstallableProgram};
//!
//! fn selected_branch<P: InstallableProgram>(home: &Home<P>) {
//!     let _ = home.active_branch();
//! }
//! ```
//!
//! ```compile_fail,E0599
//! use worth_query_host::{Home, InstallableProgram};
//!
//! fn undo<P: InstallableProgram>(home: &Home<P>) {
//!     home.undo();
//! }
//! ```
//!
//! ```compile_fail,E0599
//! use worth_query_host::{Home, InstallableProgram};
//!
//! fn redo<P: InstallableProgram>(home: &Home<P>) {
//!     home.redo();
//! }
//! ```

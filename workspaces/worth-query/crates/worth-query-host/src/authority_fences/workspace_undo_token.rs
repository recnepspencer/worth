//! Only an observed head authorizes a navigation attempt.
//!
//! ```
//! use worth_query_host::InstallableProgram;
//! use worth_query_host::facade::undo::{SessionUndo, UndoDenial};
//!
//! fn step<P: InstallableProgram>(undo: &SessionUndo<'_, '_, P>) -> Result<(), UndoDenial> {
//!     undo.undo(undo.cursor()?.head)?;
//!     undo.redo(undo.cursor()?.head)?;
//!     Ok(())
//! }
//! ```
//!
//! ```compile_fail,E0451
//! use worth_query_host::facade::undo::UndoHeadToken;
//!
//! fn forge() -> UndoHeadToken {
//!     UndoHeadToken { branch: todo!(), commit: todo!(), generation: 0 }
//! }
//! ```
//!
//! ```compile_fail,E0451
//! use worth_query_host::facade::undo::UndoHeadToken;
//!
//! fn retarget(observed: UndoHeadToken) -> UndoHeadToken {
//!     UndoHeadToken { generation: observed.generation() + 1, ..observed }
//! }
//! ```
//!
//! ```compile_fail,E0599
//! use worth_query_host::InstallableProgram;
//! use worth_query_host::facade::undo::{SessionUndo, UndoHeadToken};
//!
//! fn undo<P: InstallableProgram>(undo: &SessionUndo<'_, '_, P>) {
//!     let _ = undo.undo(UndoHeadToken::default());
//! }
//! ```
//!
//! ```compile_fail,E0061
//! use worth_query_host::InstallableProgram;
//! use worth_query_host::facade::undo::SessionUndo;
//!
//! fn undo<P: InstallableProgram>(undo: &SessionUndo<'_, '_, P>) {
//!     let _ = undo.undo();
//! }
//! ```
//!
//! ```compile_fail,E0061
//! use worth_query_host::InstallableProgram;
//! use worth_query_host::facade::undo::SessionUndo;
//!
//! fn redo<P: InstallableProgram>(undo: &SessionUndo<'_, '_, P>) {
//!     let _ = undo.redo();
//! }
//! ```
//!
//! ```compile_fail,E0308
//! use worth_query_host::InstallableProgram;
//! use worth_query_host::facade::{ExpectedHeadToken, undo::SessionUndo};
//!
//! fn undo<P: InstallableProgram>(session: &SessionUndo<'_, '_, P>, token: ExpectedHeadToken) {
//!     let _ = session.undo(token);
//! }
//! ```

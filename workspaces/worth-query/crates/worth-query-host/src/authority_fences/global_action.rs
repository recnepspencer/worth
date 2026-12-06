//! Submit a global action through the session's global handle.
//!
//! ```
//! use worth_query_host::{GlobalAction, facade::WorthQueryHostSession};
//! use worth_query_host::facade::declaration::{
//!     application_operation::{ApplicationMutationBinding, ApplicationMutationScopeBinding, ApplicationMutationScopeResolution},
//!     application_program::ApplicationProgramDefinition,
//!     application_schema::{ApplicationSchema, fragment::{Fragment, Global, RecordSelection}},
//! };
//!
//! fn submit<S, P, B>(session: &WorthQueryHostSession<'_, S, P>, action: GlobalAction<S, B>)
//! where
//!     S: ApplicationSchema,
//!     P: ApplicationProgramDefinition<S>,
//!     B: ApplicationMutationBinding<S>,
//!     B::ScopeBinding: ApplicationMutationScopeResolution<S, B::PrincipalIdentity>,
//!     <<B::ScopeBinding as ApplicationMutationScopeBinding<S>>::Field as RecordSelection>::Fragment:
//!         Fragment<Truth = Global>,
//! {
//!     let _ = session.global().run(action);
//! }
//! ```
//!
//! A branch session's action entry point only takes branched intents.
//!
//! ```compile_fail,E0277
//! use worth_query_host::{GlobalAction, facade::WorthQueryHostSession};
//! use worth_query_host::facade::declaration::{
//!     application_operation::{ApplicationMutationBinding, ApplicationMutationScopeBinding, ApplicationMutationScopeResolution},
//!     application_program::ApplicationProgramDefinition,
//!     application_schema::{ApplicationSchema, fragment::{Fragment, Global, RecordSelection}},
//! };
//!
//! fn submit<S, P, B>(session: &WorthQueryHostSession<'_, S, P>, action: GlobalAction<S, B>)
//! where
//!     S: ApplicationSchema,
//!     P: ApplicationProgramDefinition<S>,
//!     B: ApplicationMutationBinding<S>,
//!     B::ScopeBinding: ApplicationMutationScopeResolution<S, B::PrincipalIdentity>,
//!     <<B::ScopeBinding as ApplicationMutationScopeBinding<S>>::Field as RecordSelection>::Fragment:
//!         Fragment<Truth = Global>,
//! {
//!     let _ = session.run(action);
//! }
//! ```

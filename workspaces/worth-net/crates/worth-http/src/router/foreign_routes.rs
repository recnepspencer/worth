//! Route registration is fenced by both Query's schema and the HTTP program's exposure.
//!
//! ```
//! use http::Method;
//! use serde::Serialize;
//! use worth_http::facade::{HttpExtract, HttpQueryRoute, WorthHttpRouterBuilder};
//! use worth_query_decl::facade::application_schema::ApplicationSchema;
//! use worth_query_host::{InstallableProgram, facade::WorthQuerySessionQuery};
//!
//! fn register<S, P, Q, E>(router: WorthHttpRouterBuilder<S, P>, extractor: E)
//! where
//!     S: ApplicationSchema,
//!     P: InstallableProgram<Schema = S> + HttpQueryRoute<Q>,
//!     Q: WorthQuerySessionQuery<S> + 'static,
//!     Q::Row: Serialize,
//!     E: HttpExtract<Q>,
//! {
//!     let _ = router.route_query::<Q, E>(Method::GET, "/query", extractor);
//! }
//! ```
//!
//! Even an explicit exposure cannot turn another schema's Query into this one's.
//!
//! ```compile_fail,E0277
//! use http::Method;
//! use serde::Serialize;
//! use worth_http::facade::{HttpExtract, HttpQueryRoute, WorthHttpRouterBuilder};
//! use worth_query_decl::facade::application_schema::ApplicationSchema;
//! use worth_query_host::{InstallableProgram, facade::WorthQuerySessionQuery};
//!
//! fn register<S, Foreign, P, Q, E>(router: WorthHttpRouterBuilder<S, P>, extractor: E)
//! where
//!     S: ApplicationSchema,
//!     Foreign: ApplicationSchema,
//!     P: InstallableProgram<Schema = S> + HttpQueryRoute<Q>,
//!     Q: WorthQuerySessionQuery<Foreign> + 'static,
//!     Q::Row: Serialize,
//!     E: HttpExtract<Q>,
//! {
//!     let _ = router.route_query::<Q, E>(Method::GET, "/query", extractor);
//! }
//! ```
//!
//! A second program sharing this schema has to expose the Query itself.
//!
//! ```compile_fail,E0277
//! use http::Method;
//! use serde::Serialize;
//! use worth_http::facade::{HttpExtract, HttpQueryRoute, WorthHttpRouterBuilder};
//! use worth_query_decl::facade::application_schema::ApplicationSchema;
//! use worth_query_host::{InstallableProgram, facade::WorthQuerySessionQuery};
//!
//! fn register<S, P, Other, Q, E>(router: WorthHttpRouterBuilder<S, P>, extractor: E)
//! where
//!     S: ApplicationSchema,
//!     P: InstallableProgram<Schema = S>,
//!     Other: InstallableProgram<Schema = S> + HttpQueryRoute<Q>,
//!     Q: WorthQuerySessionQuery<S> + 'static,
//!     Q::Row: Serialize,
//!     E: HttpExtract<Q>,
//! {
//!     let _ = router.route_query::<Q, E>(Method::GET, "/query", extractor);
//! }
//! ```

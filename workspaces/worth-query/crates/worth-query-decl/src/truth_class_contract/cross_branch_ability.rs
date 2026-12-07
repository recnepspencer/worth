//! Projection declarations require an explicit ability.
//!
//! ```
//! use worth_query_decl::facade::{WorthCrossBranchProjection, WorthQuerySchema, worth_query_ability, worth_query_native_scalar_bindings};
//! use worth_query_decl::facade::cross_branch_projection::CrossBranchProjectionDeclaration;
//! use worth_query_decl::facade::application_schema::fragment::Global;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(schema, members(), global_fragments(Catalog))]
//! pub struct Schema;
//! worth_query_native_scalar_bindings!(pub CatalogCodecs);
//! #[derive(WorthQuerySchema)]
//! #[worth_query(fragment, truth = Global, bindings = CatalogCodecs, members(Scope))]
//! pub struct Catalog;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), reference(Schema, Catalog))]
//! pub struct Scope;
//! worth_query_ability!(ReadProjection scoped_to Scope, in Schema);
//! #[derive(WorthCrossBranchProjection)]
//! #[worth_query(schema = Schema, ability = ReadProjection::reference())]
//! struct Projection;
//! assert_eq!(Projection::ABILITY.ability(), "ReadProjection");
//! ```
//!
//! ```compile_fail
//! use worth_query_decl::facade::{WorthCrossBranchProjection, WorthQuerySchema, worth_query_ability, worth_query_native_scalar_bindings};
//! use worth_query_decl::facade::application_schema::fragment::Global;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(schema, members(), global_fragments(Catalog))]
//! pub struct Schema;
//! worth_query_native_scalar_bindings!(pub CatalogCodecs);
//! #[derive(WorthQuerySchema)]
//! #[worth_query(fragment, truth = Global, bindings = CatalogCodecs, members(Scope))]
//! pub struct Catalog;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), reference(Schema, Catalog))]
//! pub struct Scope;
//! worth_query_ability!(ReadProjection scoped_to Scope, in Schema);
//! #[derive(WorthCrossBranchProjection)]
//! #[worth_query(schema = Schema)]
//! struct Projection;
//! ```

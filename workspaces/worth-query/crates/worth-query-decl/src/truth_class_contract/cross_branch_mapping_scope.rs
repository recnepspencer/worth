//! Entity mapping cannot take readers. The reducer can borrow the global selection.
//!
//! ```
//! use worth_query_decl::facade::{WorthCrossBranchProjection, WorthQuerySchema, worth_query_ability, worth_query_native_scalar_bindings};
//! use worth_query_decl::facade::cross_branch_projection::*;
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
//! struct Reserved(u64);
//! impl CrossBranchProjectionRow for Reserved {
//!     const ENTITY: &'static str = "Scope";
//!     fn decode(_: &CrossBranchRowFields<'_>) -> Result<Self, CrossBranchFieldDenial> {
//!         Ok(Self(1))
//!     }
//! }
//! worth_query_ability!(ReadProjection scoped_to Scope, in Schema);
//! #[derive(WorthCrossBranchProjection)]
//! #[worth_query(schema = Schema, ability = ReadProjection::reference())]
//! struct Projection;
//! impl WorthCrossBranchProjectionSpec for Projection {
//!     type Row = Reserved;
//!     type Key = u64;
//!     type Contribution = u64;
//!     type Output = u64;
//!     fn map_entity(_: EntityId, delta: &EntityProjectionDelta<Reserved>) -> Option<(u64, u64)> {
//!         delta.after().map(|row| (7, row.0))
//!     }
//!     fn reduce_key(
//!         _: &u64, contributions: &BranchContributionSet<'_, u64>, _: &CrossBranchGlobal<'_>,
//!     ) -> u64 {
//!         contributions.entries().map(|(_, &value)| value).sum()
//!     }
//! }
//! struct Capacity;
//! impl WorthQueryCrossBranchInvariant for Capacity {
//!     type Projection = Projection;
//!     fn admit(
//!         &self,
//!         changes: &[CrossBranchProjectionChange<u64, u64>],
//!         _: &CrossBranchGlobal<'_>,
//!     ) -> Result<(), CrossBranchInvariantRefusal> {
//!         match changes.iter().any(|change| change.after.is_some_and(|sum| sum > 3)) {
//!             true => Err(CrossBranchInvariantRefusal { code: "capacity_exceeded", detail: String::new() }),
//!             false => Ok(()),
//!         }
//!     }
//! }
//! struct NoGlobal;
//! impl CrossBranchGlobalSource for NoGlobal {
//!     fn value(&self, _: EntityId, _: &str, _: &str, _: &str) -> Result<Option<AspectValue>, CrossBranchFieldDenial> {
//!         Ok(None)
//!     }
//!     fn find(&self, _: &str, _: &str, _: &str, _: &AspectValue) -> Result<Option<EntityId>, CrossBranchFieldDenial> {
//!         Ok(None)
//!     }
//! }
//! let change = CrossBranchProjectionChange { key: 7, before: Some(3), after: Some(4) };
//! let refused = Capacity.admit(&[change], &CrossBranchGlobal::new(&NoGlobal));
//! assert_eq!(refused.unwrap_err().code, "capacity_exceeded");
//! ```
//!
//! ```compile_fail,E0050
//! use worth_query_decl::facade::{WorthCrossBranchProjection, WorthQuerySchema, worth_query_ability, worth_query_native_scalar_bindings};
//! use worth_query_decl::facade::cross_branch_projection::*;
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
//! struct Reserved(u64);
//! impl CrossBranchProjectionRow for Reserved {
//!     const ENTITY: &'static str = "Scope";
//!     fn decode(_: &CrossBranchRowFields<'_>) -> Result<Self, CrossBranchFieldDenial> {
//!         Ok(Self(1))
//!     }
//! }
//! struct SiblingBranchReader;
//! worth_query_ability!(ReadProjection scoped_to Scope, in Schema);
//! #[derive(WorthCrossBranchProjection)]
//! #[worth_query(schema = Schema, ability = ReadProjection::reference())]
//! struct Projection;
//! impl WorthCrossBranchProjectionSpec for Projection {
//!     type Row = Reserved;
//!     type Key = u64;
//!     type Contribution = u64;
//!     type Output = u64;
//!     fn map_entity(
//!         _: EntityId, delta: &EntityProjectionDelta<Reserved>,
//!         _: &CrossBranchGlobal<'_>, _: &SiblingBranchReader,
//!     ) -> Option<(u64, u64)> {
//!         delta.after().map(|row| (7, row.0))
//!     }
//!     fn reduce_key(
//!         _: &u64, contributions: &BranchContributionSet<'_, u64>, _: &CrossBranchGlobal<'_>,
//!     ) -> u64 {
//!         contributions.entries().map(|(_, &value)| value).sum()
//!     }
//! }
//! ```

//! An application can declare separate branched and global fragments. A
//! branched task can carry the stable key of its global category as a scalar.
//!
//! ```
//! use worth_query_decl::facade::*;
//! use worth_query_decl::facade::application_schema::{ApplicationSchema, fragment::Global};
//!
//! #[derive(WorthQuerySchema)]
//! #[worth_query(schema, members(Work), global_fragments(Catalog))]
//! pub struct Workspace;
//! worth_query_native_scalar_bindings!(pub Codecs);
//! #[derive(WorthQuerySchema)]
//! #[worth_query(fragment, bindings = Codecs, members(Task))]
//! pub struct Work;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(fragment, truth = Global, bindings = Codecs, members(Category))]
//! pub struct Catalog;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(TaskDetails), reference(Workspace, Work))]
//! pub struct Task;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(CategoryDetails), reference(Workspace, Catalog))]
//! pub struct Category;
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = TaskDetails, fragment = Work, entity = Task)]
//! pub struct TaskRow { pub category_key: u64 }
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = CategoryDetails, fragment = Catalog, entity = Category)]
//! pub struct CategoryRow {
//!     #[worth_query(equality, unique, read_only)]
//!     pub key: u64,
//! }
//!
//! Workspace::declaration().unwrap();
//! Workspace::global_declaration().unwrap().unwrap();
//! ```
//!
//! A global entity must name its owning fragment with `reference`. An entity
//! that inherits branched placement cannot also belong to a global fragment.
//!
//! ```compile_fail,E0277
//! use worth_query_decl::facade::WorthQuerySchema;
//! use worth_query_decl::facade::application_schema::fragment::Global;
//!
//! #[derive(WorthQuerySchema)]
//! #[worth_query(schema, members(Work), global_fragments(Catalog))]
//! pub struct Workspace;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(fragment, members(Task))]
//! pub struct Work;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(fragment, truth = Global, members(Task))]
//! pub struct Catalog;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects())]
//! pub struct Task;
//! ```
//!

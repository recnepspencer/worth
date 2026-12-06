//! A schema root declares its branched and global fragments separately.
//!
//! ```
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
//! #[worth_query(fragment, truth = Global, members(Category))]
//! pub struct Catalog;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), reference(Workspace, Work))]
//! pub struct Task;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), reference(Workspace, Catalog))]
//! pub struct Category;
//! ```
//!
//! A global fragment cannot include a branched fragment in its members.
//!
//! ```compile_fail,E0271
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
//! #[worth_query(fragment, truth = Global, members(Category, Work))]
//! pub struct Catalog;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), reference(Workspace, Work))]
//! pub struct Task;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), reference(Workspace, Catalog))]
//! pub struct Category;
//! ```

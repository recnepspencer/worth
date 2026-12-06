//! A global relation can connect two global entities.
//!
//! ```
//! use worth_query_decl::facade::WorthQuerySchema;
//! use worth_query_decl::facade::application_schema::{ApplicationSchema, fragment::Global};
//!
//! #[derive(WorthQuerySchema)]
//! #[worth_query(schema, members(Work), global_fragments(Catalog))]
//! pub struct Workspace;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(fragment, members(Task))]
//! pub struct Work;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(fragment, truth = Global, members(Category, Group))]
//! pub struct Catalog;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), reference(Workspace, Work))]
//! pub struct Task;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), relations(BelongsTo), reference(Workspace, Catalog))]
//! pub struct Category;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), reference(Workspace, Catalog))]
//! pub struct Group;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(relation, from = Category, to = Group, reference(Workspace, Catalog))]
//! pub struct BelongsTo;
//!
//! Workspace::global_declaration().unwrap().unwrap();
//! ```
//!
//! A global relation cannot point to a branched entity.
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
//! #[worth_query(fragment, truth = Global, members(Category, Group))]
//! pub struct Catalog;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), reference(Workspace, Work))]
//! pub struct Task;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), relations(BelongsTo), reference(Workspace, Catalog))]
//! pub struct Category;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(), reference(Workspace, Catalog))]
//! pub struct Group;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(relation, from = Category, to = Task, reference(Workspace, Catalog))]
//! pub struct BelongsTo;
//! ```

//! Branch actions can declare writes to branched columns.
//!
//! ```
//! use worth_query_decl::facade::*;
//! use worth_query_decl::facade::application_schema::fragment::Global;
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
//! pub struct TaskRow { pub title: String }
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = CategoryDetails, fragment = Catalog, entity = Category)]
//! pub struct CategoryRow { pub title: String }
//! worth_query_structured_value_binding!(pub RenameInput for () { identity: "workspace.rename" });
//! worth_query_operation!(pub Rename for Workspace, input RenameInput;
//!     access { writes: [TaskRow::COL.title]; }
//! );
//! ```
//!
//! A global column requires a global action.
//!
//! ```compile_fail,E0277
//! use worth_query_decl::facade::*;
//! use worth_query_decl::facade::application_schema::fragment::Global;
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
//! pub struct TaskRow { pub title: String }
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = CategoryDetails, fragment = Catalog, entity = Category)]
//! pub struct CategoryRow { pub title: String }
//! worth_query_structured_value_binding!(pub RenameInput for () { identity: "workspace.rename" });
//! worth_query_operation!(pub Rename for Workspace, input RenameInput;
//!     access { writes: [CategoryRow::COL.title]; }
//! );
//! ```
//!

//! A branch action can declare a bundle from a branched record.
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
//! pub struct TaskRow {
//!     #[worth_query(equality, unique, read_only)]
//!     pub key: u64,
//!     pub title: String,
//! }
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = CategoryDetails, fragment = Catalog, entity = Category)]
//! pub struct CategoryRow { pub title: String }
//! worth_query_structured_value_binding!(pub RenameInput for () { identity: "workspace.rename" });
//! worth_query_operation!(@scoped_action [TaskRow::COL.key]
//!     pub Rename for Workspace, input RenameInput;
//!     access { creates: [Task]; init_records: [TaskRow]; write_records: [TaskRow]; }
//! );
//! worth_query_operation!(@scoped_action [CategoryRow::COL.title]
//!     pub RenameCategory for Workspace, input RenameInput;
//!     access { creates: [Category]; init_records: [CategoryRow]; write_records: [CategoryRow]; }
//! );
//! let _ = TaskRow::WRITABLE_COLS.title;
//! ```
//!
//! A branch action cannot declare writes to a global record.
//!
//! ```compile_fail,E0271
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
//! pub struct TaskRow {
//!     #[worth_query(equality, unique, read_only)]
//!     pub key: u64,
//!     pub title: String,
//! }
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = CategoryDetails, fragment = Catalog, entity = Category)]
//! pub struct CategoryRow { pub title: String }
//! worth_query_structured_value_binding!(pub RenameInput for () { identity: "workspace.rename" });
//! worth_query_operation!(@scoped_action [TaskRow::COL.key]
//!     pub Rename for Workspace, input RenameInput;
//!     access { write_records: [CategoryRow]; }
//! );
//! ```
//!
//! A read-only key is absent from the writable selectors.
//!
//! ```compile_fail,E0609
//! use worth_query_decl::facade::*;
//!
//! #[derive(WorthQuerySchema)]
//! #[worth_query(schema, members(Work))]
//! pub struct Workspace;
//! worth_query_native_scalar_bindings!(pub Codecs);
//! #[derive(WorthQuerySchema)]
//! #[worth_query(fragment, bindings = Codecs, members(Task))]
//! pub struct Work;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(TaskDetails), reference(Workspace, Work))]
//! pub struct Task;
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = TaskDetails, fragment = Work, entity = Task)]
//! pub struct TaskRow {
//!     #[worth_query(read_only)]
//!     pub key: u64,
//!     pub title: String,
//! }
//! let _ = TaskRow::WRITABLE_COLS.key;
//! ```
//!
//! A branch action cannot initialize a global record.
//!
//! ```compile_fail,E0271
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
//! pub struct TaskRow {
//!     #[worth_query(equality, unique, read_only)]
//!     pub key: u64,
//!     pub title: String,
//! }
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = CategoryDetails, fragment = Catalog, entity = Category)]
//! pub struct CategoryRow { pub title: String }
//! worth_query_structured_value_binding!(pub RenameInput for () { identity: "workspace.rename" });
//! worth_query_operation!(@scoped_action [TaskRow::COL.key]
//!     pub Rename for Workspace, input RenameInput;
//!     access { creates: [Category]; init_records: [CategoryRow]; }
//! );
//! ```

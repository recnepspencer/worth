#[doc = concat!("```rust\n", include_str!("gate_zero/todo_app.rs"), "\n```")]
mod task_board {}

/// Invariant applicability must be explicit even when the closure is available.
///
/// ```compile_fail
/// use worth_query_decl::facade::{
///     WorthQueryInvariant, WorthQuerySchema,
///     application_schema::{fragment::NativeScalars, ApplicationInvariantCostPosture},
/// };
/// #[derive(WorthQuerySchema)]
/// #[worth_query(schema, owner = "reference.limit", bindings = NativeScalars, members(Item))]
/// struct Schema;
/// #[derive(WorthQuerySchema)]
/// #[worth_query(entity, aspects())]
/// struct Item;
/// #[derive(WorthQueryInvariant)]
/// #[worth_query(schema = Schema, id = "limit", point = CommitBoundary, enforce = BlockCommit,
///     cost = ApplicationInvariantCostPosture::Touched, groups(SchemaCompliance),
///     reads(worth_query_decl::facade::application_schema::ApplicationInvariantScopeTarget::Entity("Item".into())))]
/// struct Limit;
/// ```
mod invariant_applicability {}

/// An explicit provider is checked against the relational provider at compile time.
///
/// ```compile_fail,E0080
/// use worth_query_decl::facade::{WorthQueryInvariant, application_schema::*};
/// struct Schema;
/// #[derive(WorthQueryInvariant)]
/// #[worth_query(schema = Schema, id = "limit", point = CommitBoundary, enforce = BlockCommit,
///     provider = "other-provider", cost = ApplicationInvariantCostPosture::Touched,
///     groups(SchemaCompliance), reads(ApplicationInvariantScopeTarget::Entity("Item".into())),
///     applies = reads)]
/// struct Limit;
/// ```
mod invariant_provider {}

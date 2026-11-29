#[doc = concat!("```rust\n", include_str!("gate_zero/todo_app.rs"), "\n```")]
mod task_board {}

#[doc = concat!(
    "```rust\n",
    include_str!("../../worth-query-court-decl-host-macros/tests/worth_query_court_decl_host_macros/gate_zero_cad_feature.rs"),
    "\n```"
)]
mod cad_feature {}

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
///     cost = ApplicationInvariantCostPosture::Touched, provider = "LimitProvider", groups(SchemaCompliance),
///     reads(worth_query_decl::facade::application_schema::ApplicationInvariantScopeTarget::Entity("Item".into())))]
/// struct Limit;
/// ```
mod invariant_applicability {}

//! Graph-brand authority in workflow authoring.
//!
//! ```no_run
//! use worth_query_host::facade::declaration::application_program::{
//!     ApplicationWorkflowDefinitionBuilder, ApplicationWorkflowNodeRef,
//!     ApplicationWorkflowSpec, ApplicationWorkflowTerminalNode,
//! };
//! enum GraphB {}
//! fn start<S: ApplicationWorkflowSpec>(
//!     builder: &mut ApplicationWorkflowDefinitionBuilder<S, GraphB>,
//!     node: &ApplicationWorkflowNodeRef<GraphB, ApplicationWorkflowTerminalNode>,
//! ) {
//!     builder.start(node);
//! }
//! ```
//!
//! ```compile_fail,E0271
//! use worth_query_host::facade::declaration::application_program::{
//!     ApplicationWorkflowDefinitionBuilder, ApplicationWorkflowNodeRef,
//!     ApplicationWorkflowSpec, ApplicationWorkflowTerminalNode,
//! };
//! enum GraphA {}
//! enum GraphB {}
//! fn start<S: ApplicationWorkflowSpec>(
//!     builder: &mut ApplicationWorkflowDefinitionBuilder<S, GraphB>,
//!     node: &ApplicationWorkflowNodeRef<GraphA, ApplicationWorkflowTerminalNode>,
//! ) {
//!     builder.start(node);
//! }
//! ```
//!
//! Guarded mutation posture is checked during execution. The ordinary lane
//! returns `RequiresWorkflowTransition` without issuing workflow authority.

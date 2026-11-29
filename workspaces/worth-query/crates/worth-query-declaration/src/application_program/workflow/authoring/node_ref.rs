use std::marker::PhantomData;

use super::{ApplicationWorkflowAuthoringDenial, ApplicationWorkflowNodeIdentity};

/// A typed connection endpoint that belongs to one authored graph brand.
///
/// ```
/// use worth_query_declaration::facade::application_program::{
///     ApplicationWorkflowDefinitionBuilder, ApplicationWorkflowNodeRef,
///     ApplicationWorkflowSpec, ApplicationWorkflowTerminalNode,
/// };
/// enum Graph {}
/// fn start<S: ApplicationWorkflowSpec>(
///     builder: &mut ApplicationWorkflowDefinitionBuilder<S, Graph>,
///     node: &ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowTerminalNode>,
/// ) { builder.start(node); }
/// ```
///
/// ```compile_fail
/// use worth_query_declaration::facade::application_program::{
///     ApplicationWorkflowDefinitionBuilder, ApplicationWorkflowNodeRef,
///     ApplicationWorkflowSpec, ApplicationWorkflowTerminalNode,
/// };
/// enum FirstGraph {}
/// enum SecondGraph {}
/// fn start<S: ApplicationWorkflowSpec>(
///     builder: &mut ApplicationWorkflowDefinitionBuilder<S, FirstGraph>,
///     node: &ApplicationWorkflowNodeRef<SecondGraph, ApplicationWorkflowTerminalNode>,
/// ) { builder.start(node); }
/// ```
pub struct ApplicationWorkflowNodeRef<Graph, Kind> {
    pub(super) identity: ApplicationWorkflowNodeIdentity,
    pub(super) marker: PhantomData<fn() -> (Graph, Kind)>,
}

impl<Graph, Kind> std::fmt::Debug for ApplicationWorkflowNodeRef<Graph, Kind> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("ApplicationWorkflowNodeRef").field(&self.identity).finish()
    }
}

impl<Graph, Kind> PartialEq for ApplicationWorkflowNodeRef<Graph, Kind> {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
    }
}

impl<Graph, Kind> Eq for ApplicationWorkflowNodeRef<Graph, Kind> {}

impl<Graph, Kind> Clone for ApplicationWorkflowNodeRef<Graph, Kind> {
    fn clone(&self) -> Self {
        Self {
            identity: self.identity.clone(),
            marker: PhantomData,
        }
    }
}

impl<Graph, Kind> ApplicationWorkflowNodeRef<Graph, Kind> {
    pub fn identity(&self) -> &ApplicationWorkflowNodeIdentity {
        &self.identity
    }

    pub(super) fn qualified<TargetGraph>(
        &self,
        occurrence: &str,
    ) -> Result<ApplicationWorkflowNodeRef<TargetGraph, Kind>, ApplicationWorkflowAuthoringDenial> {
        Ok(ApplicationWorkflowNodeRef {
            identity: self
                .identity
                .prefixed(occurrence)
                .map_err(ApplicationWorkflowAuthoringDenial::InvalidIdentity)?,
            marker: PhantomData,
        })
    }
}

pub(super) mod binding_seal {
    pub trait Sealed {}
}

#[allow(private_bounds)]
pub trait ApplicationWorkflowInputBinding<Kind>: binding_seal::Sealed {
    type Graph;

    #[doc(hidden)]
    fn workflow_node_identity(&self) -> &ApplicationWorkflowNodeIdentity;
}

#[allow(private_bounds)]
pub trait ApplicationWorkflowOutputBinding<Kind>: binding_seal::Sealed {
    type Graph;

    #[doc(hidden)]
    fn workflow_node_identity(&self) -> &ApplicationWorkflowNodeIdentity;
}

impl<Graph, Kind> binding_seal::Sealed for ApplicationWorkflowNodeRef<Graph, Kind> {}

impl<Graph, Kind> ApplicationWorkflowInputBinding<Kind> for ApplicationWorkflowNodeRef<Graph, Kind> {
    type Graph = Graph;

    fn workflow_node_identity(&self) -> &ApplicationWorkflowNodeIdentity {
        &self.identity
    }
}

impl<Graph, Kind> ApplicationWorkflowOutputBinding<Kind> for ApplicationWorkflowNodeRef<Graph, Kind> {
    type Graph = Graph;

    fn workflow_node_identity(&self) -> &ApplicationWorkflowNodeIdentity {
        &self.identity
    }
}

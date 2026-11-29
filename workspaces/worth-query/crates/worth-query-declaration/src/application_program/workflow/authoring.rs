use std::{
    collections::{BTreeMap, BTreeSet},
    marker::PhantomData,
};

use crate::{
    application_capability::ApplicationCapabilityMarkerIdentity,
    application_operation::ApplicationMutationBinding,
    application_query::ApplicationQueryMarkerIdentity,
    application_schema::{
        ApplicationEffectMarkerIdentity, ApplicationInboundOccurrenceBinding,
        ApplicationOperationMarkerIdentity,
    },
};

use super::{
    ApplicationWorkflowApprovalRef, ApplicationWorkflowAssessmentRef,
    ApplicationWorkflowAwaitInbound, ApplicationWorkflowCondition,
    ApplicationWorkflowConditionOperands, ApplicationWorkflowConnection,
    ApplicationWorkflowDefinitionIdentity, ApplicationWorkflowDefinitionLimits,
    ApplicationWorkflowEvidenceJoinPolicy, ApplicationWorkflowInboundRef,
    ApplicationWorkflowInboundWait, ApplicationWorkflowNode, ApplicationWorkflowNodeIdentity,
    ApplicationWorkflowNodeKind, ApplicationWorkflowOperationRef, ApplicationWorkflowSpec,
    ApplicationWorkflowSubjectSelector, AuthoredWorkflowDefinition,
};

mod command;
mod component;
mod connections;
mod denial;
mod global_actions;
pub use command::{ApplicationWorkflowAuthoringCommand, ApplicationWorkflowCommandAdapter};
pub use component::{
    ApplicationWorkflowComponentBuilder, ApplicationWorkflowComponentInputBinding,
    ApplicationWorkflowComponentInputPort, ApplicationWorkflowComponentNodeRef,
    ApplicationWorkflowComponentOutputBinding, ApplicationWorkflowComponentOutputPort,
    AuthoredWorkflowComponent, ExpandedWorkflowComponent, ExpandedWorkflowComponentInComponent,
};
pub use denial::{ApplicationWorkflowAuthoringDenial, ApplicationWorkflowComponentResource};

pub enum ApplicationWorkflowOperationNode {}
pub enum ApplicationWorkflowAwaitInboundNode {}
pub enum ApplicationWorkflowAssessmentNode {}
pub enum ApplicationWorkflowConditionNode {}
pub enum ApplicationWorkflowApprovalNode {}
pub enum ApplicationWorkflowEvidenceJoinNode {}
pub enum ApplicationWorkflowTerminalNode {}

mod node_ref;
use node_ref::binding_seal;
pub use node_ref::{
    ApplicationWorkflowInputBinding, ApplicationWorkflowNodeRef, ApplicationWorkflowOutputBinding,
};

pub struct ApplicationWorkflowDefinitionBuilder<Spec, Graph = Spec>
where
    Spec: ApplicationWorkflowSpec,
{
    identity: ApplicationWorkflowDefinitionIdentity,
    limits: ApplicationWorkflowDefinitionLimits,
    start: Option<ApplicationWorkflowNodeIdentity>,
    nodes: Vec<ApplicationWorkflowNode>,
    node_is_operation: BTreeMap<ApplicationWorkflowNodeIdentity, bool>,
    connections: Vec<ApplicationWorkflowConnection>,
    global_actions: Vec<super::ApplicationWorkflowGlobalAction>,
    component_expansions: Vec<super::ApplicationWorkflowComponentExpansion>,
    component_occurrences: BTreeSet<String>,
    component_expansion_usage: component::ComponentExpansionUsage,
    marker: PhantomData<fn() -> (Spec, Graph)>,
}

impl<Spec> ApplicationWorkflowDefinitionBuilder<Spec>
where
    Spec: ApplicationWorkflowSpec,
{
    pub fn new(
        identity: impl Into<String>,
        limits: ApplicationWorkflowDefinitionLimits,
    ) -> Result<Self, ApplicationWorkflowAuthoringDenial> {
        Self::new_branded(identity, limits)
    }
}

impl<Spec: ApplicationWorkflowSpec, Graph> ApplicationWorkflowDefinitionBuilder<Spec, Graph> {
    /// Begin a definition whose authoring references carry the chosen graph brand.
    pub fn new_branded(
        identity: impl Into<String>,
        limits: ApplicationWorkflowDefinitionLimits,
    ) -> Result<Self, ApplicationWorkflowAuthoringDenial> {
        Ok(Self {
            identity: ApplicationWorkflowDefinitionIdentity::new(identity)
                .map_err(ApplicationWorkflowAuthoringDenial::InvalidIdentity)?,
            limits,
            start: None,
            nodes: Vec::new(),
            node_is_operation: BTreeMap::new(),
            connections: Vec::new(),
            global_actions: Vec::new(),
            component_expansions: Vec::new(),
            component_occurrences: BTreeSet::new(),
            component_expansion_usage: component::ComponentExpansionUsage::default(),
            marker: PhantomData,
        })
    }

    pub fn operation<Operation>(
        &mut self,
        identity: impl Into<String>,
        requires_workflow_authority: bool,
    ) -> Result<
        ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowOperationNode>,
        ApplicationWorkflowAuthoringDenial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Spec::Schema> + 'static,
    {
        self.push_node(
            identity,
            ApplicationWorkflowNodeKind::Operation {
                operation: ApplicationWorkflowOperationRef::declared::<Spec, Operation>(),
                requires_workflow_authority,
            },
        )
    }

    /// Wait for the exact installed inbound completion of a prior operation.
    /// This declaration does not receive an occurrence or resume an instance.
    pub fn await_inbound<Effect>(
        &mut self,
        identity: impl Into<String>,
        origin: &ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowOperationNode>,
        inbound: ApplicationInboundOccurrenceBinding<Effect>,
        wait: ApplicationWorkflowInboundWait,
    ) -> Result<
        ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowAwaitInboundNode>,
        ApplicationWorkflowAuthoringDenial,
    >
    where
        Effect: ApplicationEffectMarkerIdentity<Spec::Schema> + 'static,
    {
        self.push_node(
            identity,
            ApplicationWorkflowNodeKind::AwaitInbound(ApplicationWorkflowAwaitInbound::new(
                origin.identity().clone(),
                ApplicationWorkflowInboundRef::declared::<Spec, Effect>(inbound),
                wait,
            )),
        )
    }

    pub fn assessment<Query>(
        &mut self,
        identity: impl Into<String>,
    ) -> Result<
        ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowAssessmentNode>,
        ApplicationWorkflowAuthoringDenial,
    >
    where
        Query: ApplicationQueryMarkerIdentity<Spec::Schema> + 'static,
    {
        self.assessment_for::<Query>(identity, ApplicationWorkflowSubjectSelector::Resource)
    }

    pub fn assessment_for<Query>(
        &mut self,
        identity: impl Into<String>,
        subject: ApplicationWorkflowSubjectSelector,
    ) -> Result<
        ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowAssessmentNode>,
        ApplicationWorkflowAuthoringDenial,
    >
    where
        Query: ApplicationQueryMarkerIdentity<Spec::Schema> + 'static,
    {
        self.push_node(
            identity,
            ApplicationWorkflowNodeKind::Assessment(
                ApplicationWorkflowAssessmentRef::declared_for::<Spec, Query>(subject),
            ),
        )
    }

    pub fn assessment_when_related_relation_present<Query, Relation, From, To>(
        &mut self,
        identity: impl Into<String>,
        relation: crate::application_schema::ApplicationRelationRef<
            Spec::Schema,
            Relation,
            From,
            To,
        >,
    ) -> Result<
        ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowAssessmentNode>,
        ApplicationWorkflowAuthoringDenial,
    >
    where
        Query: ApplicationQueryMarkerIdentity<Spec::Schema> + 'static,
    {
        self.push_node(
            identity,
            ApplicationWorkflowNodeKind::Assessment(
                ApplicationWorkflowAssessmentRef::declared_when_related_relation_present::<
                    Spec,
                    Query,
                    Relation,
                    From,
                    To,
                >(relation),
            ),
        )
    }

    pub fn operation_binding<Binding>(
        &mut self,
        identity: impl Into<String>,
    ) -> Result<
        ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowOperationNode>,
        ApplicationWorkflowAuthoringDenial,
    >
    where
        Binding: ApplicationMutationBinding<Spec::Schema>,
    {
        self.push_node(
            identity,
            ApplicationWorkflowNodeKind::Operation {
                operation: ApplicationWorkflowOperationRef::declared_binding::<Spec, Binding>(),
                requires_workflow_authority: Binding::WORKFLOW_POSTURE.requires_workflow_authority(),
            },
        )
    }

    /// A condition node deciding by the Bool expression `source` over the
    /// query results `operands` name.
    pub fn condition(
        &mut self,
        identity: impl Into<String>,
        source: &str,
        operands: ApplicationWorkflowConditionOperands<Spec>,
    ) -> Result<
        ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowConditionNode>,
        ApplicationWorkflowAuthoringDenial,
    > {
        let condition = ApplicationWorkflowCondition::parse(source, operands.into_operands())
            .map_err(ApplicationWorkflowAuthoringDenial::Condition)?;
        self.push_node(identity, ApplicationWorkflowNodeKind::Condition(condition))
    }

    pub fn approval<Capability>(
        &mut self,
        identity: impl Into<String>,
    ) -> Result<
        ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowApprovalNode>,
        ApplicationWorkflowAuthoringDenial,
    >
    where
        Capability: ApplicationCapabilityMarkerIdentity<Schema = Spec::Schema> + 'static,
    {
        self.push_node(
            identity,
            ApplicationWorkflowNodeKind::Approval(ApplicationWorkflowApprovalRef::declared::<
                Spec,
                Capability,
            >()),
        )
    }

    pub fn evidence_join(
        &mut self,
        identity: impl Into<String>,
        policy: ApplicationWorkflowEvidenceJoinPolicy,
    ) -> Result<
        ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowEvidenceJoinNode>,
        ApplicationWorkflowAuthoringDenial,
    > {
        self.push_node(identity, ApplicationWorkflowNodeKind::EvidenceJoin(policy))
    }

    pub fn terminal(
        &mut self,
        identity: impl Into<String>,
    ) -> Result<
        ApplicationWorkflowNodeRef<Graph, ApplicationWorkflowTerminalNode>,
        ApplicationWorkflowAuthoringDenial,
    > {
        self.push_node(identity, ApplicationWorkflowNodeKind::Terminal)
    }

    pub fn expand_component(
        &mut self,
        occurrence: &str,
        component: &AuthoredWorkflowComponent<Spec>,
    ) -> Result<ExpandedWorkflowComponent<Graph>, ApplicationWorkflowAuthoringDenial> {
        component::expand(self, occurrence, component)
    }

    pub fn finish(
        self,
    ) -> Result<AuthoredWorkflowDefinition<Spec>, ApplicationWorkflowAuthoringDenial> {
        Ok(AuthoredWorkflowDefinition {
            identity: self.identity,
            limits: self.limits,
            start: self.start,
            nodes: self.nodes,
            connections: self.connections,
            global_actions: self.global_actions,
            component_expansions: self.component_expansions,
            marker: PhantomData,
        })
    }

    fn push_node<Kind>(
        &mut self,
        identity: impl Into<String>,
        kind: ApplicationWorkflowNodeKind,
    ) -> Result<ApplicationWorkflowNodeRef<Graph, Kind>, ApplicationWorkflowAuthoringDenial> {
        let identity = ApplicationWorkflowNodeIdentity::new(identity)
            .map_err(ApplicationWorkflowAuthoringDenial::InvalidIdentity)?;
        self.push_erased(identity.clone(), kind)?;
        Ok(ApplicationWorkflowNodeRef {
            identity,
            marker: PhantomData,
        })
    }

    fn push_erased(
        &mut self,
        identity: ApplicationWorkflowNodeIdentity,
        kind: ApplicationWorkflowNodeKind,
    ) -> Result<(), ApplicationWorkflowAuthoringDenial> {
        if self.node_is_operation.contains_key(&identity) {
            return Err(ApplicationWorkflowAuthoringDenial::DuplicateNode(identity));
        }
        self.node_is_operation
            .insert(identity.clone(), kind.is_operation());
        self.nodes
            .push(ApplicationWorkflowNode::new(identity, kind));
        Ok(())
    }
}

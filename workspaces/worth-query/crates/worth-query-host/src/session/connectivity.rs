//! Connectivity of one installed graph read at the session's selected commit.
use super::{WorthQueryHostSession, WorthQuerySessionSnapshot};
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeBinding,
        ApplicationQueryScopeResolution,
    },
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::primary_graph::WorthQueryApplicationProjection;
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationReadObservation, WorthQueryApplicationRequestQueryDenial,
    WorthQueryGovernedReadAccess,
};

pub use worth_query_execution::facade::application_invariants::WorthQueryRelationWalkLimits;
pub use worth_query_execution::facade::graph_inspection::{
    ConnectivityInspectionBudget, SelectedConnectivity, SelectedConnectivityRequest,
    WorthQueryConnectivityRead,
};

type Binding<S, I> = <I as ApplicationQueryIntent<S>>::Binding;
type Marker<S, I> = <Binding<S, I> as ApplicationQueryBinding<S>>::Query;
type Scope<S, I> = <Binding<S, I> as ApplicationQueryBinding<S>>::ScopeBinding;
type Row<S, I> = <<Binding<S, I> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type Denial = WorthQueryApplicationRequestQueryDenial;

/// The relation slot must be a direct, complete self-relation projection of
/// the installed query. The graph is induced by the query's disclosed roots.
pub struct WorthQueryConnectivityRequest<Schema, Intent, Capability, Operation, Input> {
    pub subject: Intent,
    pub read: WorthQueryGovernedReadAccess<Schema, Capability, Operation, Input>,
    pub relation_slot: &'static str,
    pub selection: SelectedConnectivityRequest,
    pub budget: ConnectivityInspectionBudget,
}

impl<Schema, Intent, Capability, Operation, Input>
    WorthQueryConnectivityRequest<Schema, Intent, Capability, Operation, Input>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    Scope<Schema, Intent>: ApplicationQueryScopeResolution<
        Schema,
        <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
    >,
    Row<Schema, Intent>: WorthQueryApplicationProjection<Schema, Marker<Schema, Intent>>,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
    Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
    Input: ApplicationCapabilityRequest<
            Schema,
            Capability,
            Scope = <Scope<Schema, Intent> as ApplicationQueryScopeBinding<Schema>>::Scope,
        > + Clone
        + 'static,
{
    pub fn inspect<Program>(
        self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
    ) -> Result<WorthQueryConnectivityRead<Marker<Schema, Intent>>, Denial> {
        self.inspect_in(session, None)
    }

    pub fn inspect_at<Program>(
        self,
        snapshot: &WorthQuerySessionSnapshot<'_, '_, Schema, Program>,
    ) -> Result<WorthQueryConnectivityRead<Marker<Schema, Intent>>, Denial> {
        self.inspect_in(snapshot.session, Some(&snapshot.observation))
    }

    fn inspect_in<Program>(
        self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
        observation: Option<&WorthQueryApplicationReadObservation>,
    ) -> Result<WorthQueryConnectivityRead<Marker<Schema, Intent>>, Denial> {
        let scope = session.fresh_scope();
        let principal = session.call_principal();
        let base = session.request_as(&principal, &scope);
        let query = match observation {
            Some(observation) => base.at(observation).query(self.subject),
            None => base.query(self.subject),
        };
        session
            .with_funded_advancement(&scope, |phase| {
                query.inspect_connectivity_in_advancement(
                    &phase,
                    self.read,
                    self.relation_slot,
                    self.selection,
                    self.budget,
                )
            })
            .map_err(Denial::ExecutionRequest)?
    }
}

/// Walk a disclosed, complete self-relation in its declared direction.
/// The root must be present in the authorized query's result.
pub struct WorthQueryRelationWalkRequest<Schema, Intent, Capability, Operation, Input> {
    pub subject: Intent,
    pub read: WorthQueryGovernedReadAccess<Schema, Capability, Operation, Input>,
    pub relation_slot: &'static str,
    pub root: worth_relational::facade::identity::EntityId,
    pub limits: WorthQueryRelationWalkLimits,
    pub budget: ConnectivityInspectionBudget,
}

/// Connectivity over the installed, disclosed graph selected by this Session.
pub struct SessionGraph<'call, 'home, Schema: ApplicationSchema, Program> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

pub use worth_foundational::facade::{ContentRefId, ContentRefId as ContentRef};

/// Reachability and the exact evidence used to answer it.
pub struct Reachability<Query> {
    pub reached: bool,
    pub read: WorthQueryConnectivityRead<Query>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn graph(&self) -> SessionGraph<'_, 'home, Schema, Program> {
        SessionGraph { session: self }
    }
}

impl<Schema: ApplicationSchema, Program> SessionGraph<'_, '_, Schema, Program> {
    /// A complete breadth-first walk or a typed read refusal. Disclosed vertices
    /// and edges come from the same installed query and selected branch.
    /// An unguarded, stored one-hop scope path proves membership by seeking
    /// from each reached candidate back to the admitted scope. Filtered and
    /// derived selections use the installed query's complete root selection.
    pub fn walk<Intent, Capability, Operation, Input>(
        &self,
        request: WorthQueryRelationWalkRequest<Schema, Intent, Capability, Operation, Input>,
    ) -> Result<WorthQueryConnectivityRead<Marker<Schema, Intent>>, Denial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        Scope<Schema, Intent>: ApplicationQueryScopeResolution<
            Schema,
            <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
        Row<Schema, Intent>: WorthQueryApplicationProjection<Schema, Marker<Schema, Intent>>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<
                Schema,
                Capability,
                Scope = <Scope<Schema, Intent> as ApplicationQueryScopeBinding<Schema>>::Scope,
            > + Clone
            + 'static,
    {
        WorthQueryConnectivityRequest {
            subject: request.subject,
            read: request.read,
            relation_slot: request.relation_slot,
            selection: SelectedConnectivityRequest::BoundedRelationWalk {
                root: request.root,
                limits: request.limits,
            },
            budget: request.budget,
        }
        .inspect(self.session)
    }
    /// Returns the complete reflexive transitive closure as a set, or
    /// refuses if either walk bound prevents a complete result.
    pub fn closure<Intent, Capability, Operation, Input>(
        &self,
        request: WorthQueryRelationWalkRequest<Schema, Intent, Capability, Operation, Input>,
    ) -> Result<WorthQueryConnectivityRead<Marker<Schema, Intent>>, Denial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        Scope<Schema, Intent>: ApplicationQueryScopeResolution<
            Schema,
            <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
        Row<Schema, Intent>: WorthQueryApplicationProjection<Schema, Marker<Schema, Intent>>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<
                Schema,
                Capability,
                Scope = <Scope<Schema, Intent> as ApplicationQueryScopeBinding<Schema>>::Scope,
            > + Clone
            + 'static,
    {
        WorthQueryConnectivityRequest {
            subject: request.subject,
            read: request.read,
            relation_slot: request.relation_slot,
            selection: SelectedConnectivityRequest::DirectedClosure {
                root: request.root,
                limits: request.limits,
            },
            budget: request.budget,
        }
        .inspect(self.session)
    }

    /// Checks a target against a complete closure at the same disclosed commit.
    pub fn reaches<Intent, Capability, Operation, Input>(
        &self,
        request: WorthQueryRelationWalkRequest<Schema, Intent, Capability, Operation, Input>,
        target: worth_relational::facade::identity::EntityId,
    ) -> Result<Reachability<Marker<Schema, Intent>>, Denial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        Scope<Schema, Intent>: ApplicationQueryScopeResolution<
            Schema,
            <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
        Row<Schema, Intent>: WorthQueryApplicationProjection<Schema, Marker<Schema, Intent>>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<
                Schema,
                Capability,
                Scope = <Scope<Schema, Intent> as ApplicationQueryScopeBinding<Schema>>::Scope,
            > + Clone
            + 'static,
    {
        let read = self.closure(request)?;
        let SelectedConnectivity::DirectedClosure(vertices) = &read.connectivity else {
            unreachable!("directed closure only produces set-valued connectivity");
        };
        Ok(Reachability {
            reached: vertices.contains(&target),
            read,
        })
    }
}

impl<Schema: ApplicationSchema, Program> WorthQueryHostSession<'_, Schema, Program> {
    pub fn bounded_relation_walk<Intent, Capability, Operation, Input>(
        &self,
        request: WorthQueryRelationWalkRequest<Schema, Intent, Capability, Operation, Input>,
    ) -> Result<WorthQueryConnectivityRead<Marker<Schema, Intent>>, Denial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        Scope<Schema, Intent>: ApplicationQueryScopeResolution<
            Schema,
            <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
        Row<Schema, Intent>: WorthQueryApplicationProjection<Schema, Marker<Schema, Intent>>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<
                Schema,
                Capability,
                Scope = <Scope<Schema, Intent> as ApplicationQueryScopeBinding<Schema>>::Scope,
            > + Clone
            + 'static,
    {
        self.graph().walk(request)
    }
}

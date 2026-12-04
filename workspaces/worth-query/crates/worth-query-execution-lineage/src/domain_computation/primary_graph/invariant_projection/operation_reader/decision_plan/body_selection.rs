//! The bounded adjacency observer seals optional predecessor selection and liveness.
use super::{
    ApplicationSchema, WorthQueryApplicationOperationInvariantProjectionReader,
    WorthQueryInvariantEntityIdentity,
};
use crate::domain_computation::primary_graph::application_contribution::QueryRequestExecution;
use crate::domain_computation::primary_graph::handler::outcome::HandlerExecutionDenial;
use crate::domain_computation::primary_graph::operation_body::PreparedBodySelection;
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationBodyRequirementDirection as Direction,
    ApplicationOperationBodyRequirementSource as Source, ApplicationOperationDecisionReadTarget,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as Denial;
impl<Schema: ApplicationSchema, Operation>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation>
{
    pub fn body_related_selection<Entity>(
        &mut self,
        root: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        selection: &ApplicationOperationDecisionReadTarget,
        execution: &QueryRequestExecution<'_>,
        context: &mut worth_execution::MapKernelContext<'_, '_>,
    ) -> Result<Option<PreparedBodySelection<Schema>>, HandlerExecutionDenial> {
        self.body_directed_selection(root, selection, Direction::Outgoing, execution, context)
    }

    fn body_directed_selection<Entity>(
        &mut self,
        root: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        selection: &ApplicationOperationDecisionReadTarget,
        direction: Direction,
        execution: &QueryRequestExecution<'_>,
        context: &mut worth_execution::MapKernelContext<'_, '_>,
    ) -> Result<Option<PreparedBodySelection<Schema>>, HandlerExecutionDenial> {
        let ApplicationOperationDecisionReadTarget::Relation { relation, from, to } = selection
        else {
            unreachable!("installed body relation selection");
        };
        let source = Source::RelatedItemCount {
            relation: relation.clone(),
            from: from.clone(),
            to: to.clone(),
            direction,
        };
        let selected = self.observed_requirement_collection(root, &source, execution, context)?;
        let entity_id = match selected.ids.as_slice() {
            [] => return Ok(None),
            [id] => *id,
            _ => {
                return Err(HandlerExecutionDenial::new(Denial::new(
                    Kind::AmbiguousRelation,
                    relation,
                )))
            }
        };
        let terminal = match direction {
            Direction::Outgoing => to,
            Direction::Incoming => from,
        };
        Ok(Some(self.body_observed_selection(entity_id, terminal)?))
    }

    /// Only body observers pass IDs from their sealed native endpoint collections.
    pub(crate) fn body_observed_selection(
        &self,
        entity_id: worth_relational::facade::identity::EntityId,
        terminal: &str,
    ) -> Result<PreparedBodySelection<Schema>, HandlerExecutionDenial> {
        let kind = self.reader.layout.entity_kind(terminal).ok_or_else(|| {
            HandlerExecutionDenial::new(Denial::new(Kind::MissingAuthoritativeFact, terminal))
        })?;
        let identity = WorthQueryInvariantEntityIdentity::<Schema, ()> {
            entity_id,
            kind,
            entity: terminal.into(),
            authority_identity: self.reader.authority_identity,
            phase: self
                .reader
                .native
                .candidate_identity()
                .map(|id| id.qualification()),
            _marker: std::marker::PhantomData,
        };
        let target = self
            .mutation_target(&identity)
            .map_err(HandlerExecutionDenial::new)?;
        Ok(PreparedBodySelection { identity, target })
    }

    pub fn body_path_selection<Entity>(
        &mut self,
        root: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        path: &worth_query_declaration::facade::application_query::ApplicationQueryRootPathMeaning,
        execution: &QueryRequestExecution<'_>,
        context: &mut worth_execution::MapKernelContext<'_, '_>,
    ) -> Result<Option<PreparedBodySelection<Schema>>, HandlerExecutionDenial> {
        if !path.guards().is_empty() || root.entity.as_ref() != path.start_entity()
            || path.steps().iter().any(|step| step.traversal() != worth_query_declaration::facade::application_query::ApplicationQueryRootPathTraversal::OneHop) {
            return Err(HandlerExecutionDenial::new(Denial::new(
                Kind::MissingAuthoritativeFact,
                path.start_entity(),
            )));
        }
        let identity = WorthQueryInvariantEntityIdentity::<Schema, ()> {
            entity_id: root.entity_id,
            kind: root.kind,
            entity: root.entity.clone(),
            authority_identity: root.authority_identity,
            phase: root.phase,
            _marker: std::marker::PhantomData,
        };
        let target = self
            .mutation_target(&identity)
            .map_err(HandlerExecutionDenial::new)?;
        let mut current = PreparedBodySelection { identity, target };
        for step in path.steps() {
            if current.identity.entity.as_ref() != step.parent_entity() {
                return Err(HandlerExecutionDenial::new(Denial::new(
                    Kind::MissingAuthoritativeFact,
                    step.parent_entity(),
                )));
            }
            let selection = ApplicationOperationDecisionReadTarget::Relation {
                relation: step.relation().into(),
                from: step.from().into(),
                to: step.to().into(),
            };
            let direction = match step.direction() {
                worth_query_declaration::facade::application_query::RelationDirection::Forward => {
                    Direction::Outgoing
                }
                worth_query_declaration::facade::application_query::RelationDirection::Reverse => {
                    Direction::Incoming
                }
            };
            let Some(selected) = self.body_directed_selection(
                &current.identity,
                &selection,
                direction,
                execution,
                context,
            )?
            else {
                return Ok(None);
            };
            current = selected;
        }
        if current.identity.entity.as_ref() != path.terminal_entity() {
            return Err(HandlerExecutionDenial::new(Denial::new(
                Kind::MissingAuthoritativeFact,
                path.terminal_entity(),
            )));
        }
        Ok(Some(current))
    }
}

impl<Schema: ApplicationSchema, Operation, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation, MUTABLE>
{
    /// Whether the exact outgoing edge `root -> target` exists. The complete bounded
    /// adjacency is observed and recorded, so a later edge or its removal invalidates.
    pub fn body_related_contains<Entity>(
        &mut self,
        root: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        selection: &ApplicationOperationDecisionReadTarget,
        target: &WorthQueryInvariantEntityIdentity<Schema, ()>,
        execution: &QueryRequestExecution<'_>,
        context: &mut worth_execution::MapKernelContext<'_, '_>,
    ) -> Result<bool, HandlerExecutionDenial> {
        let ApplicationOperationDecisionReadTarget::Relation { relation, from, to } = selection
        else {
            return Err(HandlerExecutionDenial::new(Denial::new(
                Kind::MissingAuthoritativeFact,
                "body relation selection",
            )));
        };
        let source = Source::RelatedItemCount {
            relation: relation.clone(),
            from: from.clone(),
            to: to.clone(),
            direction: Direction::Outgoing,
        };
        let observed = self.observed_requirement_collection(root, &source, execution, context)?;
        Ok(target.entity.as_ref() == to.as_str() && observed.ids.contains(&target.entity_id))
    }
}

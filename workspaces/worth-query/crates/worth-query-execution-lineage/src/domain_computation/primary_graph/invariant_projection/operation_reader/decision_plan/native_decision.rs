//! Admission and tracked field facts are independent of application and member types.
use super::super::super::native_read::NativeIdentity;
use super::*;
use worth_foundational::facade::AspectFieldLocator;
use worth_query_declaration::facade::application_schema::fragment::ColumnIdentity;
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;
use worth_query_installation::facade::WorthQueryCompiledApplicationOperationContracts as Contracts;

pub struct NativeDecision<'a, S> {
    layout:
        &'a crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout,
    bindings:
        &'a worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
    authority: u64,
    phase: Option<worth_relational::facade::runtime::RelationalAppliedCandidateReadQualification>,
    contracts: Option<&'a Contracts>,
    source_query: Option<&'a dyn crate::ports::SourceQueryReaderPort<S>>,
    facts: &'a mut super::super::DecisionReads,
}
impl<'r, S: ApplicationSchema, O, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, 'r, S, O, MUTABLE>
{
    #[inline(always)]
    pub(crate) fn native_decision(&mut self) -> NativeDecision<'_, S> {
        NativeDecision {
            layout: self.reader.layout,
            bindings: self.reader.value_bindings,
            authority: self.reader.authority_identity,
            phase: self
                .reader
                .native
                .candidate_identity()
                .map(|id| id.qualification()),
            contracts: self.admitted_contracts.as_deref(),
            source_query: self.source_query,
            facts: self.decision_facts,
        }
    }
}
impl<S> NativeDecision<'_, S> {
    pub fn new<'a>(
        layout: &'a crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout,
        bindings: &'a worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
        authority: u64,
        phase: Option<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadQualification,
        >,
        contracts: Option<&'a Contracts>,
        source_query: Option<&'a dyn crate::ports::SourceQueryReaderPort<S>>,
        facts: &'a mut super::super::DecisionReads,
    ) -> NativeDecision<'a, S> {
        NativeDecision {
            layout,
            bindings,
            authority,
            phase,
            contracts,
            source_query,
            facts,
        }
    }
    pub fn admit_target(
        &self,
        target: &ApplicationOperationDecisionReadTarget,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial> {
        admit_value_target(self.contracts, self.source_query, target)
    }
    pub(in super::super) fn record_outcome(
        &mut self,
        key: WorthQueryApplicationFactKey,
        outcome: super::super::decision_reads::DecisionReadOutcome,
    ) {
        self.facts.record(key, outcome);
    }

    /// Records that this decision depends on `identity` continuing to exist.
    pub fn observe_entity(
        &mut self,
        identity: NativeIdentity<'_>,
        entity: &str,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial> {
        super::settled_reads::admit_entity(self.source_query, entity, identity.entity_id)?;
        self.observe_entity_identity(identity, entity)
    }

    /// Record the identity of an already selected prior output write role.
    pub(in super::super) fn observe_entity_identity(
        &mut self,
        identity: NativeIdentity<'_>,
        entity: &str,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial> {
        self.admit_target(&ApplicationOperationDecisionReadTarget::Entity {
            entity: entity.to_owned(),
        })?;
        if !identity.local_to(self.authority, self.phase, entity) {
            return Err(WorthQueryInvariantDecisionPlanDenial::new(
                WorthQueryInvariantDecisionPlanDenialKind::ForeignIdentity,
                entity,
            ));
        }
        self.facts.record(
            WorthQueryApplicationFactKey::Entity {
                entity: entity.to_owned(),
                entity_id: identity.entity_id,
            },
            DecisionReadOutcome::Observed,
        );
        Ok(())
    }

    pub fn require_field(
        &mut self,
        identity: NativeIdentity<'_>,
        field: ColumnIdentity,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial> {
        field.installed(self.bindings.fragments()).map_err(|_| {
            WorthQueryInvariantDecisionPlanDenial::new(
                WorthQueryInvariantDecisionPlanDenialKind::FieldNotInstalled,
                field.field(),
            )
        })?;
        self.tracked_field(identity, &field.locus()).map(|_| ())
    }
    pub fn tracked_field(
        &mut self,
        identity: NativeIdentity<'_>,
        field: &ApplicationFieldBindingLocus,
    ) -> Result<AspectFieldLocator, WorthQueryInvariantDecisionPlanDenial> {
        super::settled_reads::admit_entity(self.source_query, field.entity(), identity.entity_id)?;
        admit_target(
            self.contracts,
            &ApplicationOperationDecisionReadTarget::Field {
                entity: field.entity().to_owned(),
                aspect: field.aspect().to_owned(),
                field: field.field().to_owned(),
            },
        )?;
        self.track_admitted_field(identity, field)
    }

    fn track_admitted_field(
        &mut self,
        identity: NativeIdentity<'_>,
        field: &ApplicationFieldBindingLocus,
    ) -> Result<AspectFieldLocator, WorthQueryInvariantDecisionPlanDenial> {
        if !identity.local_to(self.authority, self.phase, field.entity()) {
            return Err(WorthQueryInvariantDecisionPlanDenial::new(
                WorthQueryInvariantDecisionPlanDenialKind::ForeignIdentity,
                field.entity(),
            ));
        }
        let locator = self
            .layout
            .field_locator(field.entity(), field.aspect(), field.field())
            .cloned()
            .ok_or_else(|| {
                WorthQueryInvariantDecisionPlanDenial::new(
                    WorthQueryInvariantDecisionPlanDenialKind::FieldNotInstalled,
                    field.field(),
                )
            })?;
        self.record_field(identity, field, locator.clone());
        Ok(locator)
    }
    /// Records the pre-image of every field of `identity`'s entity that this
    /// operation declares both writable and readable, exactly as a decision
    /// read of each would (the same tracked fact, sealed with the decision).
    ///
    /// A handler that targets an entity may then write those fields without a
    /// discarded read. Each write still finds its sealed observed fact, so a
    /// concurrent change to any observed field still makes the attempt Stale.
    /// A writable field that is not a declared read stays unobserved and still
    /// refuses `UnobservedWrite`; a foreign identity records nothing.
    pub fn observe_declared_writes(
        &mut self,
        identity: NativeIdentity<'_>,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial> {
        let Some(contracts) = self.contracts else {
            return Ok(());
        };
        let entity = identity.entity.as_ref();
        if !identity.local_to(self.authority, self.phase, entity) {
            return Ok(());
        }
        let writable = self
            .layout
            .entity_fields(entity)
            .filter(|field| field_presence::may_write(contracts.touches(), entity, field.locator))
            .filter(|field| {
                graph_reads_admit_target(
                    contracts.graph_reads(),
                    &ApplicationOperationDecisionReadTarget::Field {
                        entity: entity.to_owned(),
                        aspect: field.aspect.to_owned(),
                        field: field.field.to_owned(),
                    },
                )
            })
            .map(|field| ApplicationFieldBindingLocus::new(entity, field.aspect, field.field))
            .collect::<Vec<_>>();
        for field in writable {
            self.track_admitted_field(identity, &field)?;
        }
        Ok(())
    }
    pub fn record_field(
        &mut self,
        identity: NativeIdentity<'_>,
        field: &ApplicationFieldBindingLocus,
        locator: AspectFieldLocator,
    ) {
        let entity = field.entity();
        if let Some(presence) = self.layout.record_presence_locator(field).cloned()
            && presence != locator
            && self.contracts.is_some_and(|contract| {
                field_presence::may_write(contract.touches(), entity, &locator)
            })
        {
            self.facts.record(
                WorthQueryApplicationFactKey::Field {
                    entity: entity.to_owned(),
                    entity_id: identity.entity_id,
                    locator: presence,
                },
                DecisionReadOutcome::Observed,
            );
        }
        if self.layout.field_is_optional(entity, &locator)
            && self.contracts.is_some_and(|contract| {
                field_presence::may_write(contract.touches(), entity, &locator)
            })
        {
            self.facts.record(
                WorthQueryApplicationFactKey::AspectPresence {
                    entity: entity.to_owned(),
                    entity_id: identity.entity_id,
                    locator: locator.clone(),
                },
                DecisionReadOutcome::Observed,
            );
        }
        self.facts.record(
            WorthQueryApplicationFactKey::Field {
                entity: entity.to_owned(),
                entity_id: identity.entity_id,
                locator,
            },
            DecisionReadOutcome::Observed,
        );
    }
}
pub(super) fn admit_value_target<S>(
    contracts: Option<&Contracts>,
    source_query: Option<&dyn crate::ports::SourceQueryReaderPort<S>>,
    target: &ApplicationOperationDecisionReadTarget,
) -> Result<(), WorthQueryInvariantDecisionPlanDenial> {
    if let ApplicationOperationDecisionReadTarget::Field { entity, .. } = target
        && source_query.is_some_and(|source| source.refuses_output_search(entity))
    {
        return Err(WorthQueryInvariantDecisionPlanDenial::new(
            WorthQueryInvariantDecisionPlanDenialKind::UndeclaredDecisionTarget,
            format!("{target:?}"),
        ));
    }
    admit_target(contracts, target)
}

pub fn admit_target(
    contracts: Option<&Contracts>,
    target: &ApplicationOperationDecisionReadTarget,
) -> Result<(), WorthQueryInvariantDecisionPlanDenial> {
    if contracts.is_none_or(|contract| match target {
        ApplicationOperationDecisionReadTarget::ManagedIndex { parent } => {
            contract.managed_index_reads().contains(parent)
        }
        _ => graph_reads_admit_target(contract.graph_reads(), target),
    }) {
        Ok(())
    } else {
        Err(WorthQueryInvariantDecisionPlanDenial::new(
            WorthQueryInvariantDecisionPlanDenialKind::UndeclaredDecisionTarget,
            format!("{target:?}"),
        ))
    }
}

/// Admit and record a complete adjacency read, including a failed read.
pub(in super::super) fn decision_relations<S>(
    mut reader: super::super::super::native_read::NativeRead<'_, '_>,
    contracts: Option<&Contracts>,
    access: Option<&dyn crate::ports::SourceQueryReaderPort<S>>,
    facts: &mut super::super::DecisionReads,
    (name, source, destination): (&str, &str, &str),
    anchor: NativeIdentity<'_>,
    direction: RelationDirection,
) -> Result<
    Vec<super::super::super::relation_identity::RawInvariantRelation>,
    WorthQueryInvariantProjectionTraversalDenial,
> {
    let target = relation_target(name, source, destination);
    admit_target(contracts, &target).map_err(|denial| decision_traversal_denial(&denial))?;
    let (anchor_kind, related_kind) = match direction {
        RelationDirection::Forward => (source, destination),
        RelationDirection::Reverse => (destination, source),
    };
    super::settled_reads::admit_adjacency(access, anchor_kind, anchor.entity_id, related_kind)?;
    let before = *reader.budget;
    let relations = reader
        .collect_relations(name, source, destination, anchor, direction)
        .and_then(|relations| {
            for edge in &relations {
                super::settled_reads::admit_entity(access, source, edge.from.entity_id)
                    .and_then(|()| {
                        super::settled_reads::admit_entity(access, destination, edge.to.entity_id)
                    })
                    .map_err(|denial| decision_traversal_denial(&denial))?;
            }
            Ok(relations)
        });
    record_adjacency(
        facts,
        name,
        anchor.entity_id,
        match direction {
            RelationDirection::Forward => WorthQueryApplicationAdjacencyDirection::Outgoing,
            RelationDirection::Reverse => WorthQueryApplicationAdjacencyDirection::Incoming,
        },
        reader.budget.adjacency_recomparison_limit_since(before),
        relations.is_ok(),
    );
    relations
}

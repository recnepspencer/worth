use super::validation_engine_fixtures::*;
use std::sync::Arc;

pub(super) struct AlwaysViolatesCustomRule;
#[cfg(test)]
pub(super) struct RejectsPlannedRelationRule;
#[cfg(test)]
pub(super) struct TinyBudgetUnrelatedRule;
#[cfg(test)]
pub(super) struct BoundedBudgetUnrelatedRule;
#[cfg(test)]
pub(super) struct GraphCompositionViolatesCustomRule;
#[cfg(test)]
pub(super) struct StructuralSurfaceRule;
#[cfg(test)]
pub(super) struct PanicDuringPrepareRule;
#[cfg(test)]
pub(super) struct PanicDuringEvaluateRule;

impl CustomInvariantRule for AlwaysViolatesCustomRule {
    type Scope = ();

    fn descriptor(&self) -> CustomInvariantDescriptor {
        CustomInvariantDescriptor {
            identity: CustomInvariantSemanticIdentity {
                rule_id: CustomInvariantRuleId::new("test.custom.violation"),
                semantic_version: CustomInvariantSemanticVersion::new(1, 0),
            },
            display_name: Arc::from("Test Custom Violation"),
            operational: CustomInvariantOperationalMetadata {
                maximum_work_units: Some(std::num::NonZeroU64::new(4096).unwrap()),
                access: crate::contracts::validation::data::descriptor::CustomInvariantAccessContract {
                    read_entity_kinds: vec![crate::contracts::identity::data::primitives::KindId(1)],
                    read_relation_kinds: vec![crate::contracts::identity::data::primitives::KindId(2)],
                    affected_entity_kinds: vec![crate::contracts::identity::data::primitives::KindId(1)],
                    affected_relation_kinds: vec![crate::contracts::identity::data::primitives::KindId(2)],
                    include_relation_endpoint_entity_touches: true,
                },
                execution_point:
                    crate::contracts::validation::data::execution::InvariantExecutionPoint::CommitBoundary,
                groups: InvariantGroupSet::of(InvariantGroup::SchemaCompliance),
                cost_class: crate::contracts::validation::data::groups::InvariantCostClass::Touched,
                failure_effect:
                    crate::contracts::validation::data::execution::InvariantFailureEffect::BlockCommit,
            },
        }
    }

    fn prepare_scope(
        &self,
        _planner: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<Self::Scope, CustomInvariantPreparationError> {
        Ok(())
    }

    fn evaluate(
        &self,
        _context: &CustomInvariantExecutionContext<'_>,
        _scope: &Self::Scope,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        Ok(CustomInvariantVerdict::Violation(
            crate::contracts::validation::data::custom_rule::refusal::CustomInvariantRefusal::Empty,
        ))
    }
}

#[cfg(test)]
impl CustomInvariantRule for RejectsPlannedRelationRule {
    type Scope = ();

    fn descriptor(&self) -> CustomInvariantDescriptor {
        let mut descriptor = AlwaysViolatesCustomRule.descriptor();
        descriptor.identity.rule_id = CustomInvariantRuleId::new("test.custom.planned-relation");
        descriptor
    }

    fn prepare_scope(
        &self,
        _: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<Self::Scope, CustomInvariantPreparationError> {
        Ok(())
    }

    fn evaluate(
        &self,
        context: &CustomInvariantExecutionContext<'_>,
        _: &Self::Scope,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        Ok(if context.touched().planned_relation_creates().len() < 2 {
            CustomInvariantVerdict::Pass
        } else {
            CustomInvariantVerdict::Violation(
                crate::contracts::validation::data::custom_rule::refusal::CustomInvariantRefusal::Empty,
            )
        })
    }
}

#[cfg(test)]
impl CustomInvariantRule for TinyBudgetUnrelatedRule {
    type Scope = ();

    fn descriptor(&self) -> CustomInvariantDescriptor {
        let mut descriptor = AlwaysViolatesCustomRule.descriptor();
        descriptor.identity.rule_id = CustomInvariantRuleId::new("test.custom.tiny-unrelated");
        descriptor.operational.maximum_work_units = Some(std::num::NonZeroU64::new(1).unwrap());
        descriptor.operational.access.affected_entity_kinds = vec![KindId(999)];
        descriptor
    }

    fn prepare_scope(
        &self,
        _: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<Self::Scope, CustomInvariantPreparationError> {
        Ok(())
    }

    fn evaluate(
        &self,
        _: &CustomInvariantExecutionContext<'_>,
        _: &Self::Scope,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        Ok(CustomInvariantVerdict::Pass)
    }
}

#[cfg(test)]
impl CustomInvariantRule for BoundedBudgetUnrelatedRule {
    type Scope = ();

    fn descriptor(&self) -> CustomInvariantDescriptor {
        let mut descriptor = TinyBudgetUnrelatedRule.descriptor();
        descriptor.identity.rule_id = CustomInvariantRuleId::new("test.custom.bounded-unrelated");
        descriptor.operational.maximum_work_units = Some(std::num::NonZeroU64::new(64).unwrap());
        descriptor
    }

    fn prepare_scope(
        &self,
        _: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<Self::Scope, CustomInvariantPreparationError> {
        Ok(())
    }

    fn evaluate(
        &self,
        _: &CustomInvariantExecutionContext<'_>,
        _: &Self::Scope,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        Ok(CustomInvariantVerdict::Pass)
    }
}

#[cfg(test)]
impl CustomInvariantRule for GraphCompositionViolatesCustomRule {
    type Scope = ();

    fn descriptor(&self) -> CustomInvariantDescriptor {
        CustomInvariantDescriptor {
            identity: CustomInvariantSemanticIdentity {
                rule_id: CustomInvariantRuleId::new("test.custom.graph-composition"),
                semantic_version: CustomInvariantSemanticVersion::new(1, 0),
            },
            display_name: Arc::from("Test Graph Composition Custom Rule"),
            operational: CustomInvariantOperationalMetadata {
                maximum_work_units: Some(std::num::NonZeroU64::new(4096).unwrap()),
                access: crate::contracts::validation::data::descriptor::CustomInvariantAccessContract {
                    read_entity_kinds: vec![crate::contracts::identity::data::primitives::KindId(1)],
                    read_relation_kinds: vec![crate::contracts::identity::data::primitives::KindId(2)],
                    affected_entity_kinds: vec![crate::contracts::identity::data::primitives::KindId(1)],
                    affected_relation_kinds: vec![crate::contracts::identity::data::primitives::KindId(2)],
                    include_relation_endpoint_entity_touches: true,
                },
                execution_point:
                    crate::contracts::validation::data::execution::InvariantExecutionPoint::GraphComposition,
                groups: InvariantGroupSet::of(InvariantGroup::SchemaCompliance),
                cost_class: crate::contracts::validation::data::groups::InvariantCostClass::Touched,
                failure_effect:
                    crate::contracts::validation::data::execution::InvariantFailureEffect::BlockCommit,
            },
        }
    }

    fn prepare_scope(
        &self,
        _planner: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<Self::Scope, CustomInvariantPreparationError> {
        Ok(())
    }

    fn evaluate(
        &self,
        _context: &CustomInvariantExecutionContext<'_>,
        _scope: &Self::Scope,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        Ok(CustomInvariantVerdict::Violation(
            crate::contracts::validation::data::custom_rule::refusal::CustomInvariantRefusal::Empty,
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(test)]
pub(super) struct StructuralScope {
    visible_entities: usize,
    planned_relations: usize,
    touched_partitions: usize,
}

#[cfg(test)]
impl CustomInvariantRule for StructuralSurfaceRule {
    type Scope = StructuralScope;

    fn descriptor(&self) -> CustomInvariantDescriptor {
        CustomInvariantDescriptor {
            identity: CustomInvariantSemanticIdentity {
                rule_id: CustomInvariantRuleId::new("test.custom.structural-surface"),
                semantic_version: CustomInvariantSemanticVersion::new(1, 0),
            },
            display_name: Arc::from("Structural Surface Rule"),
            operational: CustomInvariantOperationalMetadata {
                maximum_work_units: Some(std::num::NonZeroU64::new(4096).unwrap()),
                access: crate::contracts::validation::data::descriptor::CustomInvariantAccessContract {
                    read_entity_kinds: vec![crate::contracts::identity::data::primitives::KindId(1)],
                    read_relation_kinds: vec![crate::contracts::identity::data::primitives::KindId(2)],
                    affected_entity_kinds: vec![crate::contracts::identity::data::primitives::KindId(1)],
                    affected_relation_kinds: vec![crate::contracts::identity::data::primitives::KindId(2)],
                    include_relation_endpoint_entity_touches: true,
                },
                execution_point:
                    crate::contracts::validation::data::execution::InvariantExecutionPoint::CommitBoundary,
                groups: InvariantGroupSet::of(InvariantGroup::SchemaCompliance),
                cost_class: crate::contracts::validation::data::groups::InvariantCostClass::Touched,
                failure_effect:
                    crate::contracts::validation::data::execution::InvariantFailureEffect::BlockCommit,
            },
        }
    }

    fn prepare_scope(
        &self,
        planner: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<Self::Scope, CustomInvariantPreparationError> {
        let source_entities = planner.touched().direct_visible_entity_ids();
        let traversal = planner.traversal().walk_outgoing_from(source_entities, 1)?;
        assert!(traversal.frontier_exhausted());
        Ok(StructuralScope {
            visible_entities: source_entities.len(),
            planned_relations: planner.touched().planned_relation_creates().len(),
            touched_partitions: planner.touched().touched_partitions().len(),
        })
    }

    fn evaluate(
        &self,
        context: &CustomInvariantExecutionContext<'_>,
        scope: &Self::Scope,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        let counts = context.counts();
        if counts.visible_entity_count() == scope.visible_entities
            && counts.planned_relation_create_count() == scope.planned_relations
            && counts.touched_partition_count() == scope.touched_partitions
        {
            Ok(CustomInvariantVerdict::Pass)
        } else {
            Ok(CustomInvariantVerdict::Violation(
                crate::contracts::validation::data::custom_rule::refusal::CustomInvariantRefusal::Empty,
            ))
        }
    }
}

#[cfg(test)]
impl CustomInvariantRule for PanicDuringPrepareRule {
    type Scope = ();

    fn descriptor(&self) -> CustomInvariantDescriptor {
        CustomInvariantDescriptor {
            identity: CustomInvariantSemanticIdentity {
                rule_id: CustomInvariantRuleId::new("test.custom.panic-prepare"),
                semantic_version: CustomInvariantSemanticVersion::new(1, 0),
            },
            display_name: Arc::from("Panic During Prepare"),
            operational: CustomInvariantOperationalMetadata {
                maximum_work_units: Some(std::num::NonZeroU64::new(4096).unwrap()),
                access: crate::contracts::validation::data::descriptor::CustomInvariantAccessContract {
                    read_entity_kinds: vec![crate::contracts::identity::data::primitives::KindId(1)],
                    read_relation_kinds: vec![crate::contracts::identity::data::primitives::KindId(2)],
                    affected_entity_kinds: vec![crate::contracts::identity::data::primitives::KindId(1)],
                    affected_relation_kinds: vec![crate::contracts::identity::data::primitives::KindId(2)],
                    include_relation_endpoint_entity_touches: true,
                },
                execution_point:
                    crate::contracts::validation::data::execution::InvariantExecutionPoint::CommitBoundary,
                groups: InvariantGroupSet::of(InvariantGroup::SchemaCompliance),
                cost_class: crate::contracts::validation::data::groups::InvariantCostClass::Touched,
                failure_effect:
                    crate::contracts::validation::data::execution::InvariantFailureEffect::BlockCommit,
            },
        }
    }

    fn prepare_scope(
        &self,
        _planner: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<Self::Scope, CustomInvariantPreparationError> {
        panic!("prepare panic");
    }

    fn evaluate(
        &self,
        _context: &CustomInvariantExecutionContext<'_>,
        _scope: &Self::Scope,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        Ok(CustomInvariantVerdict::Pass)
    }
}

#[cfg(test)]
impl CustomInvariantRule for PanicDuringEvaluateRule {
    type Scope = ();

    fn descriptor(&self) -> CustomInvariantDescriptor {
        CustomInvariantDescriptor {
            identity: CustomInvariantSemanticIdentity {
                rule_id: CustomInvariantRuleId::new("test.custom.panic-evaluate"),
                semantic_version: CustomInvariantSemanticVersion::new(1, 0),
            },
            display_name: Arc::from("Panic During Evaluate"),
            operational: CustomInvariantOperationalMetadata {
                maximum_work_units: Some(std::num::NonZeroU64::new(4096).unwrap()),
                access: crate::contracts::validation::data::descriptor::CustomInvariantAccessContract {
                    read_entity_kinds: vec![crate::contracts::identity::data::primitives::KindId(1)],
                    read_relation_kinds: vec![crate::contracts::identity::data::primitives::KindId(2)],
                    affected_entity_kinds: vec![crate::contracts::identity::data::primitives::KindId(1)],
                    affected_relation_kinds: vec![crate::contracts::identity::data::primitives::KindId(2)],
                    include_relation_endpoint_entity_touches: true,
                },
                execution_point:
                    crate::contracts::validation::data::execution::InvariantExecutionPoint::CommitBoundary,
                groups: InvariantGroupSet::of(InvariantGroup::SchemaCompliance),
                cost_class: crate::contracts::validation::data::groups::InvariantCostClass::Touched,
                failure_effect:
                    crate::contracts::validation::data::execution::InvariantFailureEffect::BlockCommit,
            },
        }
    }

    fn prepare_scope(
        &self,
        _planner: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<Self::Scope, CustomInvariantPreparationError> {
        Ok(())
    }

    fn evaluate(
        &self,
        _context: &CustomInvariantExecutionContext<'_>,
        _scope: &Self::Scope,
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        panic!("evaluate panic");
    }
}

//! The large seed must supply one root and one freshly created target per
//! planned edge, all in the transaction seen by the commit rule.
use std::sync::Arc;
use worth_relational::facade::{identity::KindId, runtime::*};

pub(super) struct SeedLinks;

pub(super) fn identity() -> CustomInvariantSemanticIdentity {
    CustomInvariantSemanticIdentity {
        rule_id: CustomInvariantRuleId::new("directory.seed-link-targets"),
        semantic_version: CustomInvariantSemanticVersion::new(1, 0),
    }
}

impl CustomInvariantRule for SeedLinks {
    type Scope = ();

    fn descriptor(&self) -> CustomInvariantDescriptor {
        CustomInvariantDescriptor {
            identity: identity(),
            display_name: Arc::from("Seed creates all link targets"),
            operational: CustomInvariantOperationalMetadata {
                maximum_work_units: None,
                access: CustomInvariantAccessContract {
                    affected_entity_kinds: vec![KindId(1)],
                    affected_relation_kinds: vec![KindId(2)],
                    ..CustomInvariantAccessContract::default()
                },
                execution_point: InvariantExecutionPoint::CommitBoundary,
                groups: InvariantGroupSet::of(InvariantGroup::SchemaCompliance),
                cost_class: InvariantCostClass::Touched,
                failure_effect: InvariantFailureEffect::BlockCommit,
            },
        }
    }

    fn prepare_scope(
        &self,
        _: &mut CustomInvariantScopePlanner<'_>,
    ) -> Result<(), CustomInvariantPreparationError> {
        Ok(())
    }

    fn evaluate(
        &self,
        context: &CustomInvariantExecutionContext<'_>,
        _: &(),
    ) -> Result<CustomInvariantVerdict, CustomInvariantExecutionError> {
        let relations = context.touched().planned_relation_creates().len();
        let entities = context.touched().planned_entity_creates().len();
        Ok(if relations == 0 || entities == relations + 1 {
            CustomInvariantVerdict::Pass
        } else {
            CustomInvariantVerdict::Violation(CustomInvariantRefusal::Empty)
        })
    }
}

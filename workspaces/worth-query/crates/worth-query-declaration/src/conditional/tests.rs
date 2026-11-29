use super::*;
use worth_foundational::facade::{
    AspectBinding, AspectContract, AspectContractRevision, AspectIdentity, AspectKey, AspectMask,
    AspectValue, AuthoritativeAspectChangeKind, FieldKey, ScalarAspectType,
};

fn operation_node() -> WorthQueryPortableConditionalNodeBuilder {
    WorthQueryPortableConditionalNodeDeclaration::declare(
        "gate",
        WorthQueryConditionalNodeRole::OperationGate,
    )
    .dependencies([])
    .outputs([WorthQueryConditionalNodeOutput::OperationOutput {
        projection_role: WorthQueryOperationProjectionRole::new("result").unwrap(),
    }])
    .required_context([WorthQueryConditionalNodeContext::OperationInput])
    .comparison(
        WorthQueryComparatorRequirement::FoundationalContractEquivalence,
        WorthQueryOutputEquivalenceRequirement::ExactCanonicalValue,
    )
    .output_relationship(WorthQueryOutputRelationship::IsOperationOutput)
}

fn temporal(
    condition: TemporalConditionSpec,
    wake: WorthQueryTemporalWake,
) -> Result<WorthQueryPortableConditionalNodeDeclaration, &'static str> {
    operation_node()
        .temporal(condition, wake)
        .artifact_policy(
            WorthQueryArtifactReuseEquivalence::NotReusable,
            WorthQueryMaintenancePosture::Temporal,
            WorthQueryArtifactPosture::Ephemeral,
        )
        .finish()
}

#[test]
fn clock_posture_and_duration_are_validated_when_authoring() {
    use WorthQueryTemporalWake::{MonotonicClock, OnSnapshotAdvance, WallClock};
    for (condition, wake) in [
        (TemporalConditionSpec::after(1), MonotonicClock),
        (TemporalConditionSpec::at_or_after(42), WallClock),
        (TemporalConditionSpec::at_or_after(42), MonotonicClock),
        (TemporalConditionSpec::debounce(1), MonotonicClock),
        (TemporalConditionSpec::throttle(1), MonotonicClock),
        (TemporalConditionSpec::stale_after(1), MonotonicClock),
        (
            TemporalConditionSpec::interval(
                1,
                IntervalAnchor::ExplicitTick(12),
                MissedTickPolicy::CatchUpAll,
            ),
            WallClock,
        ),
        (TemporalConditionSpec::SnapshotAdvance, OnSnapshotAdvance),
    ] {
        temporal(condition, wake).unwrap();
    }
    assert_eq!(
        temporal(
            TemporalConditionSpec::AtOrAfterUnixNanoseconds(42),
            MonotonicClock
        ),
        Err("temporal-condition-wake-mismatch")
    );
    assert_eq!(
        temporal(TemporalConditionSpec::debounce(0), MonotonicClock),
        Err("invalid-temporal-condition-duration")
    );
    assert_eq!(
        temporal(TemporalConditionSpec::at_or_after(42), OnSnapshotAdvance),
        Err("temporal-condition-wake-mismatch")
    );
}

struct Quantity;
impl WorthQueryQuantityUnit for Quantity {
    const PORTABLE_IDENTITY: &'static str = "test.quantity";
    const VALUE_FAMILY: WorthQueryQuantityValueFamily = WorthQueryQuantityValueFamily::Integer;
}

fn quantity_dependency() -> WorthQuerySemanticTruthDependency {
    WorthQuerySemanticTruthDependency::new(
        WorthQueryConditionalGraphReadRole::new("primary").unwrap(),
        AspectContract::scalar(
            AspectKey::new("quantity").unwrap(),
            AspectIdentity(1),
            AspectContractRevision(1),
            ScalarAspectType::UInt64,
        ),
        AspectMask::whole_aspect(),
        AspectBinding::EntityField {
            field: FieldKey::new("quantity").unwrap(),
        },
        WorthQuerySemanticLocality::SourceRecord,
        [AuthoritativeAspectChangeKind::FieldSet],
    )
    .unwrap()
}

#[test]
fn delta_threshold_requires_a_declared_numeric_dependency() {
    let dependency = quantity_dependency();
    let threshold = WorthQueryDeltaThreshold::new::<Quantity>(
        AspectValue::UInt64(3),
        WorthQueryDeltaComparisonDomain::AbsoluteDifference,
        WorthQueryThresholdBoundary::Inclusive,
    )
    .unwrap();
    let author = |builder: WorthQueryPortableConditionalNodeBuilder| {
        builder
            .delta_threshold(dependency.clone(), threshold.clone())
            .artifact_policy(
                WorthQueryArtifactReuseEquivalence::NotReusable,
                WorthQueryMaintenancePosture::LazyUntilObserved,
                WorthQueryArtifactPosture::Ephemeral,
            )
            .finish()
    };
    assert_eq!(
        author(operation_node()),
        Err("condition-references-undeclared-dependency")
    );
    author(operation_node().dependencies([dependency.clone()])).unwrap();
}

struct Predicate;
impl WorthQueryDomainConditionFamily for Predicate {
    const PORTABLE_IDENTITY: &'static str = "test.predicate";
}

#[test]
fn workflow_stage_predicate_carries_parameters_and_its_output_contract() {
    let stage = WorthQueryPortableConditionalNodeDeclaration::workflow_stage(
        "select",
        WorthQueryWorkflowValueContract::Bool,
    )
    .dependencies([quantity_dependency()])
    .required_context([WorthQueryConditionalNodeContext::WorkflowRun])
    .predicate::<Predicate>(
        [WorthQueryPortableConditionParameter::u64("minimum", 3).unwrap()],
        WorthQueryConditionalTrigger::DependencyChange,
    )
    .unwrap()
    .comparison(
        WorthQueryComparatorRequirement::FoundationalContractEquivalence,
        WorthQueryOutputEquivalenceRequirement::ExactCanonicalValue,
    )
    .artifact_policy(
        WorthQueryArtifactReuseEquivalence::NotReusable,
        WorthQueryMaintenancePosture::LazyUntilObserved,
        WorthQueryArtifactPosture::Ephemeral,
    )
    .finish()
    .unwrap();
    assert_eq!(stage.role(), WorthQueryConditionalNodeRole::WorkflowStage);
    assert_eq!(
        stage.outputs(),
        &[WorthQueryConditionalNodeOutput::WorkflowStageOutput {
            contract: WorthQueryWorkflowValueContract::Bool
        }]
    );
    assert_eq!(
        stage.condition().domain_specific_parameters(),
        &[WorthQueryPortableConditionParameter::u64("minimum", 3).unwrap()]
    );
}

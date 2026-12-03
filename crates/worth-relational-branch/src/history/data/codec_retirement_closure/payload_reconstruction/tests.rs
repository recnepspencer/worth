//! Finite original serial funding for pure payload reconstruction owners.
use worth_relational_contracts::internal_port::publication::patch::data::published_authoritative_patch::PublishedAuthoritativePatchOwnerPort as _;
use super::*;
pub mod optional_output;
pub mod storage_footprint;
use crate::publication::patch::data::{
    PublishedAuthoritativeFieldSet, PublishedAuthoritativePatchOperation as Op,
    PublishedAuthoritativePatchValue as Value,
};
use crate::schema::data::{AspectContractPlanRevision, LoweredAspectContractBinding};
use worth_execution::{
    CancellationSource, ExecutionRequest, ExecutionWorkCeiling, SerialMemoryBudget, SerialRequest,
};

#[test]
fn reconstruction_funds_portable_admission_and_output_until_drop() {
    let plan = scalar_plan();
    let source = scalar_patch(&plan, text("original payload"));
    let footprint = quote_footprint(None, &source, &plan, true);
    let budget = SerialMemoryBudget::new(Some(footprint.peak));
    let output = run(&budget, None, &source, &plan, true).unwrap();
    let state = output.state.as_ref().unwrap();
    assert_eq!(
        state.get(&key()).unwrap().view(),
        ContractValidatedAspectValueView::Scalar(&text("original payload"))
    );
    assert_eq!(budget.charged_memory_bytes(), footprint.retained);
    assert!(footprint.retained >= state.aspects().retained_storage_bytes().unwrap() as u64);
    assert!(budget.charged_memory_bytes() > 0);
    drop(output);
    assert_eq!(budget.charged_memory_bytes(), 0);
}

#[test]
fn reconstruction_refuses_zero_and_midphase_budget_without_changing_prior_state() {
    let plan = scalar_plan();
    let current = state(&plan, text(&"existing".repeat(512)));
    let zero = SerialMemoryBudget::new(Some(0));
    assert!(matches!(
        run(
            &zero,
            Some(&current),
            &scalar_patch(&plan, text("new")),
            &plan,
            false
        ),
        Err(Stop::Request(_))
    ));
    assert_eq!(zero.charged_memory_bytes(), 0);
    // Empty portable/admitted owners fit, but copying the actual current
    // output does not. Removing pre-application admission must fail this case.
    let small = SerialMemoryBudget::new(Some(1024));
    let (result, entered) = run_observed(
        &small,
        Some(&current),
        &PublishedAuthoritativePatch::empty(),
        &plan,
        false,
    );
    assert!(
        entered,
        "the finite scope admitted the reconstruction itself"
    );
    assert!(matches!(result, Err(Stop::Request(_))));
    assert_eq!(small.charged_memory_bytes(), 0);
    assert_eq!(
        current.get(&key()).unwrap().view(),
        ContractValidatedAspectValueView::Scalar(&text(&"existing".repeat(512)))
    );
}

#[test]
fn reconstruction_releases_large_replaced_payload_before_retaining_small_output() {
    let plan = scalar_plan();
    let current = state(&plan, text(&"discarded".repeat(1024)));
    let source = scalar_patch(&plan, text("ok"));
    // Existing caller input is borrowed, never eight newly allocated copies.
    assert!(current.owned_allocation_capacity_bytes() > 4096);
    // c65d042399/6df49ed086 add persistent-tree backing. The finite grant
    // comes from that owner's actual geometry, not a newly observed peak.
    let footprint = quote_footprint(Some(&current), &source, &plan, false);
    let small_current = state(&plan, text("before"));
    assert_eq!(
        footprint.peak,
        quote_footprint(Some(&small_current), &source, &plan, false).peak,
        "discarded input payload is borrowed, never multiplied into construction"
    );
    let budget = SerialMemoryBudget::new(Some(footprint.peak));
    let output = run(&budget, Some(&current), &source, &plan, false).unwrap();
    let actual = output.state.as_ref().unwrap();
    assert_eq!(
        actual.get(&key()).unwrap().view(),
        ContractValidatedAspectValueView::Scalar(&text("ok"))
    );
    assert_eq!(budget.charged_memory_bytes(), footprint.retained);
    assert!(actual.owned_allocation_capacity_bytes() < current.owned_allocation_capacity_bytes());
    drop(output);
    assert_eq!(budget.charged_memory_bytes(), 0);
}

#[test]
fn reconstruction_birth_canonicalizes_unique_fields_and_preserves_duplicate_refusal() {
    let plan = struct_plan();
    let source = fields_patch(&plan, &["b", "a"]);
    let changed = PublishedAuthoritativePatch::new(vec![Op::FieldLevelPatch {
        aspect_key: key(),
        aspect_identity: AspectIdentity(1),
        contract_revision: AspectContractRevision(1),
        binding: plan.executable_bindings[0].target.clone(),
        field_sets: vec![PublishedAuthoritativeFieldSet {
            field: field("a"),
            value: text("replacement"),
        }],
        field_clears: vec![field("a"), field("b")],
    }]);
    let initial = quote_footprint(None, &source, &plan, true);
    let update = quote_footprint(initial.next.as_ref(), &changed, &plan, false);
    let budget = SerialMemoryBudget::new(Some(
        initial
            .peak
            .max(initial.retained.checked_add(update.peak).unwrap()),
    ));
    let output = run(&budget, None, &source, &plan, true).unwrap();
    let ContractValidatedAspectValueView::Struct(actual) =
        output.state.as_ref().unwrap().get(&key()).unwrap().view()
    else {
        panic!("struct birth")
    };
    assert_eq!(
        actual
            .fields()
            .map(|(key, _)| key.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(
        actual,
        &StructAspectValue::new([(field("b"), text("b")), (field("a"), text("a"))]).unwrap()
    );
    let updated = run(&budget, output.state.as_ref(), &changed, &plan, false).unwrap();
    drop(output);
    let ContractValidatedAspectValueView::Struct(value) =
        updated.state.as_ref().unwrap().get(&key()).unwrap().view()
    else {
        panic!("struct update")
    };
    assert_eq!(value.get(&field("a")), Some(&text("replacement")));
    assert!(value.get(&field("b")).is_none());
    assert_eq!(budget.charged_memory_bytes(), update.retained);
    drop(updated);
    assert_eq!(budget.charged_memory_bytes(), 0);
    assert!(
        matches!(run(&budget, None, &fields_patch(&plan, &["a", "a"]), &plan, true), Err(Stop::Payload(detail)) if detail == "native birth repeats a struct field")
    );
    assert_eq!(budget.charged_memory_bytes(), 0);
}

fn run(
    budget: &SerialMemoryBudget,
    current: Option<&AuthoritativeRecordAspectState>,
    patch: &PublishedAuthoritativePatch,
    plan: &LoweredAspectContractPlan,
    creation: bool,
) -> Result<ReconstructedPayload, Stop> {
    run_observed(budget, current, patch, plan, creation).0
}
fn run_observed(
    budget: &SerialMemoryBudget,
    current: Option<&AuthoritativeRecordAspectState>,
    patch: &PublishedAuthoritativePatch,
    plan: &LoweredAspectContractPlan,
    creation: bool,
) -> (Result<ReconstructedPayload, Stop>, bool) {
    let mut entered = false;
    let cancellation = CancellationSource::new();
    let host = SerialRequest::from_memory(budget.clone(), cancellation.token(), None);
    let request = ExecutionRequest::serial(&host);
    let result = request
        .in_scope(|lease| {
            ExecutionWorkCeiling::new(request.work_ceiling()).run_with_checkpoint(
                lease,
                None,
                |context| {
                    entered = true;
                    apply(current, patch, plan, creation, lease, context)
                },
            )
        })
        .map_err(super::super::request)
        .and_then(|outcome| outcome.map_err(super::super::request))
        .and_then(|(result, _)| result);
    (result, entered)
}
fn key() -> AspectKey {
    AspectKey::new("data").unwrap()
}
fn field(name: &str) -> FieldKey {
    FieldKey::new(name).unwrap()
}
fn text(value: &str) -> AspectValue {
    AspectValue::String(InternedString::Raw(value.into()))
}
fn scalar_plan() -> LoweredAspectContractPlan {
    plan(AspectContract::scalar(
        key(),
        AspectIdentity(1),
        AspectContractRevision(1),
        ScalarAspectType::String,
    ))
}
fn struct_plan() -> LoweredAspectContractPlan {
    let shape = StructAspectShape::new(["a", "b"].map(|name| {
        FieldDeclaration::new(
            field(name),
            ScalarAspectType::String,
            FieldRequirement::Optional,
            AbsenceLaw::Optional,
            AspectEvolutionPolicy::AdditiveFieldsAllowed,
        )
        .unwrap()
    }))
    .unwrap();
    plan(AspectContract::struct_aspect(
        key(),
        AspectIdentity(1),
        AspectContractRevision(1),
        shape,
    ))
}
fn plan(contract: AspectContract) -> LoweredAspectContractPlan {
    LoweredAspectContractPlan {
        kind_id: crate::identity::data::KindId(1),
        plan_revision: AspectContractPlanRevision(1),
        exclusion_groups: Vec::new(),
        executable_bindings: std::iter::once(LoweredAspectContractBinding {
            contract,
            target: AspectBinding::EntityField {
                field: field("data"),
            },
        })
        .collect(),
    }
}
fn scalar_patch(
    plan: &LoweredAspectContractPlan,
    value: AspectValue,
) -> PublishedAuthoritativePatch {
    PublishedAuthoritativePatch::new(vec![Op::WholeAspectSet {
        aspect_key: key(),
        aspect_identity: AspectIdentity(1),
        contract_revision: AspectContractRevision(1),
        binding: plan.executable_bindings[0].target.clone(),
        value: Value::Scalar(value),
    }])
}
fn fields_patch(plan: &LoweredAspectContractPlan, names: &[&str]) -> PublishedAuthoritativePatch {
    PublishedAuthoritativePatch::new(vec![Op::FieldLevelPatch {
        aspect_key: key(),
        aspect_identity: AspectIdentity(1),
        contract_revision: AspectContractRevision(1),
        binding: plan.executable_bindings[0].target.clone(),
        field_sets: names
            .iter()
            .map(|name| PublishedAuthoritativeFieldSet {
                field: field(name),
                value: text(name),
            })
            .collect(),
        field_clears: vec![],
    }])
}
fn state(plan: &LoweredAspectContractPlan, value: AspectValue) -> AuthoritativeRecordAspectState {
    let worth_proof::TransitionOutcome::Success(value) = validate_aspect_value(
        &plan.executable_bindings[0].contract,
        ContractValidationInput::Scalar(value),
    ) else {
        panic!("pure admitted scalar")
    };
    let worth_proof::TransitionOutcome::Success(state) =
        admit_authoritative_record_aspect_state([value])
    else {
        panic!("pure admitted state")
    };
    state.into_parts().into_parts().0
}

fn quote_footprint(
    current: Option<&AuthoritativeRecordAspectState>,
    source: &PublishedAuthoritativePatch,
    plan: &LoweredAspectContractPlan,
    creation: bool,
) -> storage_footprint::Footprint {
    let host = worth_harness::facade::execution_fixture::serial_request();
    let execution = ExecutionRequest::serial(&host);
    let (mut quote, _) = execution
        .run_native_with_checkpoint(|context| {
            storage_footprint::quote(current, source, plan, creation, context)
        })
        .unwrap();
    quote.peak = quote.peak.checked_add(scope_entries()).unwrap();
    quote
}
// The tested serial adapter owns two real metered scopes: in_scope's
// run_serial and its nested run_with_checkpoint. Quote that same stack and
// callback result type through the existing owner, without any payload work.
fn scope_entries() -> u64 {
    let budget = SerialMemoryBudget::new(None);
    let cancellation = CancellationSource::new();
    let host = SerialRequest::from_memory(budget.clone(), cancellation.token(), None);
    let request = ExecutionRequest::serial(&host);
    let mut entry = None;
    let outcome = request
        .in_scope(|lease| {
            ExecutionWorkCeiling::new(request.work_ceiling()).run_with_checkpoint(
                lease,
                None,
                |_| {
                    entry = Some(budget.charged_memory_bytes());
                    // Preserve apply's exact Result type. This empty data error
                    // constructs no reconstructed payload or Original evidence.
                    Err::<ReconstructedPayload, Stop>(Stop::Payload(String::new()))
                },
            )
        })
        .unwrap()
        .unwrap();
    drop(outcome);
    assert_eq!(budget.charged_memory_bytes(), 0);
    entry.expect("both actual reconstruction scopes were entered")
}

#[test]
fn reconstruction_admission_funds_retained_field_patch_backing() {
    let plan = struct_plan();
    for names in [&["a"][..], &["a", "b"][..]] {
        let source = fields_patch(&plan, names);
        let candidate = portable_input::build(&source, &plan, false).unwrap();
        let bounds = allocation::admission(&candidate, &plan).unwrap();
        let worth_proof::TransitionOutcome::Success(patch) = readmit_portable_record_aspect_patch(
            candidate,
            PortablePatchReadmissionPurpose::RecordMutation,
            &|key: &AspectKey| plan.contract_for(key),
        ) else {
            panic!("valid mutation against the installed struct contract");
        };
        let (_, field_patch) = patch.field_patches().next().unwrap();
        assert_eq!(field_patch.mask().paths().len(), names.len());
        let mut retained = std::mem::size_of::<FieldLevelAspectPatch>()
            + field_patch.contract().owned_allocation_capacity_bytes()
            + field_patch.mask().owned_allocation_capacity_bytes();
        for (key, value) in field_patch.field_sets() {
            retained += std::mem::size_of::<(FieldKey, AspectValue)>()
                + key.owned_allocation_capacity_bytes()
                + value.owned_allocation_capacity_bytes();
        }
        assert!(bounds.retained_bytes >= retained);
    }
}

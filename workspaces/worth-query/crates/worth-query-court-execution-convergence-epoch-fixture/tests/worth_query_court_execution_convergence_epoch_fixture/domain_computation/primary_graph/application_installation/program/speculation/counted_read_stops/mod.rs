#[path = "records.rs"]
mod storage_model;
pub use storage_model::*;

worth_query_declaration::worth_query_principal_issuer!(PreviewIssuer);
mod custody;

use worth_foundational::facade::ApplicationBuildIdentity;
use worth_query_declaration::facade::application_program::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_execution::facade::application_installation::WorthQueryProgramOwner;
use worth_query_execution::facade::application_installation::{
    in_memory_program, WorthQueryApplicationLimits,
};
use worth_query_execution::facade::application_installation::{
    WorthQueryApplicationPreviewReadmissionDenial, WorthQueryApplicationPreviewRequest,
    WorthQueryProgramApplicationRuntime,
};
use worth_query_execution::facade::domain_computation::WorthQueryProductBranchAdmissionDenial as Branch;
use worth_query_execution::facade::domain_computation::{
    WorthQueryProviderSessionControlStopKind as Control,
    WorthQueryProviderSessionDenialKind as Kind,
};

use worth_query_declaration::facade::authentication::{
    WorthQueryExternalPrincipalIdentity, WorthQueryExternalPrincipalIdentityBinding,
    WorthQueryPrincipalMappingStatus, WorthQueryPrincipalMappingStatusBinding,
};

use worth_query_declaration::facade::application_schema::{
    fragment::{self, *},
    *,
};
#[derive(Clone, Copy)]
pub struct PreviewSchema;
impl Fragment for PreviewSchema {
    type Truth = worth_query_declaration::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "PreviewSchema";
    type Bindings = NoBindings;
    type Members = (PreviewMembers,);
}
impl ApplicationSchema for PreviewSchema {
    const OWNER: &'static str = "worth.query.test.preview";
    const NAME: &'static str = <Self as Fragment>::NAME;
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        fragment::declare(Self)
    }
    fn visit_compensating_action<
        V: worth_query_declaration::facade::application_aftermath::ApplicationCorrectionVisitor<Self>,
    >(
        source: std::any::TypeId,
        visitor: V,
    ) -> V::Output {
        fragment::visit_compensating_action(Self, source, visitor)
    }
}
impl PreviewSchema {
    pub fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        <Self as ApplicationSchema>::declaration()
    }
}
impl ApplicationSchemaComposition for PreviewSchema {
    type Contributions = <Self as Fragment>::Members;
}

struct PreviewBinding;
impl PreviewBinding {
    pub fn reference() -> ApplicationPrincipalBindingRef<
        PreviewSchema,
        Self,
        PreviewMapping,
        PreviewEntity,
        <PrincipalIdentity as RecordSelection>::Value,
        <PrincipalIdentity as RecordSelection>::Binding,
    > {
        ApplicationPrincipalBindingRef::from_requirements(
            "PreviewBinding",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(
                    select_field::<_, _, _, <MappingIdentity as RecordSelection>::Value, _, _>(
                        PreviewRecords,
                        PreviewMapping,
                        MappingAspect,
                        "MappingIdentity",
                    ),
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    select_field::<_, _, _, <MappingStatus as RecordSelection>::Value, _, _>(
                        PreviewRecords,
                        PreviewMapping,
                        MappingAspect,
                        "MappingStatus",
                    ),
                ),
                target: ApplicationPrincipalTargetRequirement::from_relation(
                    MappingTarget::reference(),
                ),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                    select_field::<_, _, _, u64, _, _>(
                        PreviewRecords,
                        PreviewEntity,
                        PrincipalAspect,
                        "PrincipalIdentity",
                    ),
                ),
            },
        )
    }
}

pub struct PreviewMembers;
impl ApplicationSchemaContribution<PreviewSchema> for PreviewMembers {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("worth.query.test.preview-members");
    type Members = (PreviewRecords, Contracts);
}
pub struct Contracts;
impl Registration<PreviewSchema> for Contracts {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<PreviewSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<PreviewSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder.principal_binding(PreviewBinding::reference()))
    }
}

impl
    worth_query_execution::facade::application_contribution::WorthQueryApplicationContribution<
        PreviewSchema,
    > for PreviewMembers
{
    type Configuration = ();
    fn configure(
        _: (),
        _: &mut worth_query_execution::facade::application_contribution::WorthQueryApplicationContributionSetup<
            '_,
            PreviewSchema,
        >,
    ) -> Result<
        (),
        worth_query_execution::facade::domain_computation::WorthQueryPrimaryGraphInstallationDenial,
    > {
        Ok(())
    }
}
pub struct PreviewFeature;
impl ApplicationFeature<PreviewSchema> for PreviewFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "worth.query.test.preview-feature";
}
pub struct PreviewProgram;
impl ApplicationProgramDefinition<PreviewSchema> for PreviewProgram {
    type Contributions = (PreviewMembers,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("worth.query.test.preview-program");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<PreviewSchema, PreviewFeature>().finish()]
    }
}

#[test]
fn begin_preview_preserves_admission_stops_at_every_consult() {
    let runtime = installed_preview_runtime();
    let observation = runtime
        .with_host_advancement(|phase| {
            runtime
                .on_branch(runtime.current_world())
                .select(&phase)
                .unwrap()
                .retain_application_read()
        })
        .unwrap();
    let identity = std::cell::Cell::new(0);
    worth_query_execution::test_read_stops::every_advancement_consult(
        |request, ceiling| runtime.with_application_advancement(request, |phase| {
            let ordinal = identity.get();
            identity.set(ordinal + 1);
            phase.checked_execution_request_for(runtime.product_runtime_for_test()).unwrap().run(worth_execution::ExecutionWorkCeiling::new(Some(ceiling)), |_| {
                runtime.begin_preview(&phase, &observation, WorthQueryApplicationPreviewRequest::new(format!("counted-preview-{ordinal}")))
                .map(|session| session.discard().unwrap())
                .inspect_err(|denial| {
                    if let WorthQueryApplicationPreviewReadmissionDenial::SourceSelection(cause) = denial {
                        assert!(!cause.is_transient(), "a request stop cannot defer admission");
                    }
                })
            }).unwrap().0
        }).unwrap(),
        WorthQueryApplicationPreviewReadmissionDenial::SourceSelection(Branch::Stopped(Err(Control::Cancelled))),
        WorthQueryApplicationPreviewReadmissionDenial::SourceSelection(Branch::Stopped(Ok(Kind::ExecutionResource {
            denial: worth_query_execution::facade::application_contribution::WorthQueryManagedComputationResourceDenial::WorkExhausted,
            partition_identity: None, policy_ancestor: None,
        }))),
    );
}

fn installed_preview_runtime() -> WorthQueryProgramApplicationRuntime<PreviewSchema, PreviewProgram>
{
    let program = ApplicationProgramAuthoring::<PreviewSchema, PreviewProgram>::begin()
        .validated_program()
        .unwrap();
    in_memory_program(
        program, PreviewSchema::declaration().unwrap(), ((),),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        WorthQueryApplicationLimits::new(
            worth_query_execution::court_doors_for_test::domain_computation::execution_runtime::product_world::resources::product_world_resources_for_test(worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system()),
            Default::default(),
            worth_signal::facade::runtime::SignalConditionalEvaluationBudget::development(),
        ),
        |_, graph, installed| {
            let binding = installed.principal_binding(PreviewBinding::reference()).unwrap();
            graph.bind_principal(&binding, worth_query_execution::facade::domain_computation::WorthQueryApplicationPrincipalKey::new("preview-owner").unwrap(), 1_u64,
                WorthQueryExternalPrincipalIdentity::new(PreviewIssuer, "owner").unwrap(), WorthQueryPrincipalMappingStatus::Enabled)?;
            Ok(())
        },
    ).unwrap()
}

#[test]
fn readmit_preview_keeps_source_selection_stops_at_every_consult() {
    let runtime = installed_preview_runtime();
    let observation = runtime
        .with_host_advancement(|phase| {
            runtime
                .on_branch(runtime.current_world())
                .select(&phase)
                .unwrap()
                .retain_application_read()
        })
        .unwrap();
    let identity = std::cell::Cell::new(0);
    worth_query_execution::test_read_stops::every_advancement_consult_with_door(
        |counted| {
            let ordinal = identity.get(); identity.set(ordinal + 1);
            let preview = runtime.with_host_advancement(|phase| runtime.begin_preview(&phase, &observation, WorthQueryApplicationPreviewRequest::new(format!("readmit-preview-{ordinal}")))).unwrap().unwrap();
            let preview = std::cell::RefCell::new(Some(preview));
            counted(&|request, ceiling| runtime.with_application_advancement(request, |phase| {
                phase.checked_execution_request_for(runtime.product_runtime_for_test()).unwrap().run(worth_execution::ExecutionWorkCeiling::new(Some(ceiling)), |_| preview.borrow_mut().take().unwrap().readmit(&phase, &runtime).map(|readmitted| readmitted.discard().unwrap()).map_err(|(preview, denial)| { preview.discard().unwrap(); denial })).unwrap().0
            }).unwrap())
        },
        WorthQueryApplicationPreviewReadmissionDenial::SourceSelection(Branch::Stopped(Err(Control::Cancelled))),
        WorthQueryApplicationPreviewReadmissionDenial::SourceSelection(Branch::Stopped(Ok(Kind::ExecutionResource { denial: worth_query_execution::facade::application_contribution::WorthQueryManagedComputationResourceDenial::WorkExhausted, partition_identity: None, policy_ancestor: None }))),
    );
}

#[test]
fn support_retirement_keeps_read_stops_inventory_and_active_roster_at_every_consult() {
    use worth_query_execution::facade::application_installation::WorthQueryProgramSupportRetirementFailure as Failure;
    use worth_query_installation::facade::WorthQueryProgramSupportRetirementDenial as Policy;
    let runtime = installed_preview_runtime();
    let revision = *runtime.owned_revision();
    worth_query_execution::test_read_stops::every_consult(
        |execution| match runtime.retire_program_support(execution, &revision) {
            Err(Failure::ReadExecution { stop, inventory }) => {
                assert_eq!(inventory.revision(), &revision);

                assert!(inventory.retained_program_bytes() > 0);
                assert_eq!(inventory.retained_interpretations(), 0);
                assert_eq!(inventory.mandatory_custody(), 0);
                assert!(runtime.presented_program().is_some(), "stopped retirement resets the roster to active");
                Err(stop)
            }
            Err(Failure::Policy(Policy::CurrentBranches(inventory))) => {
                assert_eq!(inventory.current_branches(), 1);
                Ok(())
            }
            other @ (Err(Failure::Policy(..) | Failure::Durability(..)) | Ok(..)) => panic!("unexpected retirement answer: {other:?}"),
        },
        Err(Control::Cancelled),
        Ok(Kind::ExecutionResource { denial: worth_query_execution::facade::application_contribution::WorthQueryManagedComputationResourceDenial::WorkExhausted, partition_identity: None, policy_ancestor: None }),
    );
}

#[test]
fn branch_creation_keeps_the_source_program_resolver_read_stop() {
    use worth_query_admission::facade::authenticated_principal::WorthQueryCancellationSource;
    use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
    let runtime = installed_preview_runtime();
    let before = runtime.current_world();
    let source = WorthQueryCancellationSource::new();
    let request = WorthQueryRequestScope::new(
        None,
        source.token(),
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let _named = runtime
        .product_runtime()
        .observe_named_read_consults_for_test();
    let observed_runtime = runtime.product_runtime().clone();
    let reached = std::rc::Rc::new(std::cell::Cell::new(false));
    let fired = std::rc::Rc::clone(&reached);
    let result = runtime
        .with_application_advancement(&request, |phase| {
            let _guard =
                worth_query_execution::test_read_stops::observe_consults_for_test(move |_| {
                    if observed_runtime.source_program_resolution_is_active_for_test()
                        && !fired.replace(true)
                    {
                        source.cancel();
                    }
                });
            runtime
                .branches()
                .fork(before)
                .components(|components| components.fork_relational().reuse_exact_signal_basis())
                .create(&phase)
        })
        .unwrap();
    assert!(
        reached.get(),
        "the source program resolver consult was reached"
    );
    assert!(matches!(
        result,
        Err(worth_query_execution::facade::product::WorthQueryProductBranchCreateError::SourceAdmission(
            Branch::Stopped(Err(Control::Cancelled))
        ))
    ));
    assert_eq!(runtime.current_world(), before);
    let child = runtime
        .with_host_advancement(|phase| {
            runtime
                .branches()
                .fork(before)
                .components(|components| components.fork_relational().reuse_exact_signal_basis())
                .create(&phase)
        })
        .unwrap()
        .expect("live retry forks the same rostered source");
    runtime
        .with_host_advancement(|phase| {
            let selected = runtime.on_branch(child).select(&phase).unwrap();
            assert_eq!(
                selected.inspect_selected_program().unwrap().revision(),
                runtime.owned_revision()
            );
        })
        .unwrap();
}

#[test]
fn failed_preview_discard_retains_original_owner_after_every_readmission_stop() {
    let runtime = installed_preview_runtime();
    let observation = runtime
        .with_host_advancement(|phase| {
            runtime
                .on_branch(runtime.current_world())
                .select(&phase)
                .unwrap()
                .retain_application_read()
        })
        .unwrap();
    let identity = std::cell::Cell::new(0);
    worth_query_execution::test_read_stops::every_advancement_consult_with_door(
        |counted| {
            let ordinal = identity.get(); identity.set(ordinal + 1);
            let mut preview = runtime.with_host_advancement(|phase| runtime.begin_preview(
                &phase, &observation, WorthQueryApplicationPreviewRequest::new(format!("discard-refusal-{ordinal}")),
            )).unwrap().unwrap();
            let observer = (*preview.handle_for_test()).liveness_observer();
            let fault = preview.reject_discard_for_test();
            let preview = std::cell::RefCell::new(Some(preview));
            let retained = std::cell::RefCell::new(None);
            let answer = counted(&|request, ceiling| runtime.with_application_advancement(request, |phase| {
                phase.checked_execution_request_for(runtime.product_runtime_for_test()).unwrap().run(worth_execution::ExecutionWorkCeiling::new(Some(ceiling)), |_| {
                    let (preview, cause) = match preview.borrow_mut().take().unwrap().readmit(&phase, &runtime) {
                        Ok(readmitted) => (readmitted.session_into_for_test(), None),
                        Err((preview, denial)) => (preview, Some(denial)),
                    };
                    let (preview, denial) = preview.discard().unwrap_err();
                    assert_eq!(denial, worth_query_execution::facade::application_installation::WorthQueryApplicationPreviewDiscardDenial::CleanupRefused);
                    assert_eq!((*preview.handle_for_test()).liveness_observer(), observer);
                    assert!(observer.admit_active_session().is_some());
                    *retained.borrow_mut() = Some(preview);
                    cause.map_or(Ok(()), Err)
                }).unwrap().0
            }).unwrap());
            drop(fault);
            let preview = retained.into_inner().unwrap();
            let readmitted = runtime.with_host_advancement(|phase| preview.readmit(&phase, &runtime)).unwrap().unwrap();
            assert_eq!((*(*readmitted.session_for_test()).handle_for_test()).liveness_observer(), observer);
            readmitted.discard().unwrap();
            assert!(observer.admit_active_session().is_none());
            answer
        },
        WorthQueryApplicationPreviewReadmissionDenial::SourceSelection(Branch::Stopped(Err(Control::Cancelled))),
        WorthQueryApplicationPreviewReadmissionDenial::SourceSelection(Branch::Stopped(Ok(Kind::ExecutionResource {
            denial: worth_query_execution::facade::application_contribution::WorthQueryManagedComputationResourceDenial::WorkExhausted,
            partition_identity: None, policy_ancestor: None,
        }))),
    );
}

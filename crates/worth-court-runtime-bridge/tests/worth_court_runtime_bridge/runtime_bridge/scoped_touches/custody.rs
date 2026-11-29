use super::*;
use worth_foundational::facade::{AspectMask, AuthoritativeAspectChangeKind, ProjectionMask};

#[test]
fn native_commit_invalidates_a_recipe_in_the_sealed_home_and_worker_drop_releases_it() {
    let (runtime, source) = setup();
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let a = create(execution, &runtime, FIRST_KIND, "alpha");
    let b = create(execution, &runtime, OTHER_KIND, "beta");
    let bridge = install_bridge(source.clone());
    let dependency = install_dependency(&source);
    let mut builder = BridgeConditionalRuntimeBuilder::with_signal_policy(
        bridge,
        worth_signal::facade::SignalRuntimePolicy::operational(),
    )
    .unwrap();
    let conditional = builder
        .install_owned_conditional(BridgeOwnedConditionalInstallationRequest {
            contract: BridgeConditionalContract::new(BridgeConditionalContractParts {
                identity: Arc::from("touch-custody"),
                dependency_count: 1,
                condition_dependency_ordinals: Vec::new(),
                condition: BridgeConditionalCondition::OnDemand,
                dependency_comparator:
                    worth_signal::facade::SignalConditionalVersionComparator::Exact,
                output_comparator: worth_signal::facade::SignalConditionalVersionComparator::Exact,
                artifact_reuse: worth_signal::facade::SignalConditionalArtifactReuse::NotReusable,
            }),
            location: BridgeConditionalLocation::operation("touch-custody"),
            dependencies: vec![dependency],
            providers: BridgeConditionalProviderSet::new()
                .trigger(Observed)
                .compute(Observed),
        })
        .unwrap();
    let owner = builder.seal().unwrap();
    let bridge = owner.serving_bridge();
    let lifecycle = owner.conditional_lifecycle_probe();
    assert_eq!(lifecycle.live_signal_graph_count(), 1);
    assert_eq!(owner.installed_conditional_definition_count(), 1);
    assert!(owner
        .admit_conditional_signal_basis(&conditional, owner.admitted_signal_basis())
        .is_ok());

    let before = bridge.latest_touch_position().unwrap();
    let branch = BranchId("main".into());
    let recipe_owner = bridge
        .scoped_recipe_owner(&BranchId("main".into()))
        .unwrap();
    let mut recipe = recipe_owner.attach_scoped_recipe().unwrap();
    let scope = BridgeRelationalRecipeScope::Aspect(a, name_aspect()).subscription();
    let key = recipe.insert(vec![scope], None, Arc::new(7)).unwrap();
    assert!(recipe.is_current(&key));
    rename(execution, &runtime, b, "beta-changed");
    assert!(recipe.is_current(&key));
    rename(execution, &runtime, a, "alpha-changed");
    assert!(!recipe.is_current(&key));

    let name = name_aspect();
    let touched = bridge
        .observe_scoped_touches_after(
            execution,
            BridgeScopedTouchRequest {
                branch: &branch,
                after: before,
                through: None,
                maximum_commits: 2,
                scope: BridgeLiveTouchScope::Scoped(CommitTouchInterest::EntityAspect(a, &name)),
            },
        )
        .unwrap();
    assert_eq!(touched.matched_commits().len(), 1);
    let identity = runtime.branch_identity(&branch).unwrap();
    let (_, truth) = source.observe_branch_basis(&identity).unwrap();
    let observed = source.retain_branch_basis_for_bridge(&truth).unwrap();
    let selected = owner
        .admit_conditional_signal_basis(&conditional, owner.admitted_signal_basis())
        .unwrap();
    let delivered = owner
        .conditional_execution_view()
        .deliver_authoritative_change(
            *execution,
            &selected,
            0,
            RelationalCommittedPatchRequest::at_snapshot(
                TruthCommitIdentity::relational(touched.matched_commits()[0].commit),
                *observed.snapshot_identity(),
            ),
        )
        .unwrap()
        .unwrap();
    assert_eq!(delivered.change_set().changes().len(), 1);
    assert!(delivered.has_conditional_successor());
    drop((delivered, selected));
    drop(conditional);
    std::thread::spawn(move || drop((bridge, owner)))
        .join()
        .unwrap();
    assert_eq!(lifecycle.live_provider_count(), 0);
    assert_eq!(lifecycle.live_signal_graph_count(), 0);
    assert!(recipe_owner.attach_scoped_recipe().is_err());
    assert!(!recipe.is_current(&key));
}

struct Observed;

impl BridgeConditionalProviderSemantics for Observed {
    type SemanticContract = ();

    fn semantic_contract(&self) {}

    fn retained_heap_bytes(
        &self,
        _: &(),
    ) -> Result<BridgeConditionalProviderHeapRetention, BridgeConditionalProviderRetentionOverflow>
    {
        Ok(BridgeConditionalProviderHeapRetention::none())
    }
}

impl BridgeConditionalTriggerProvider for Observed {
    fn requested(&self) -> bool {
        true
    }
}

impl BridgeConditionalComputeProvider for Observed {
    fn compute(
        &self,
        _: &mut dyn std::any::Any,
    ) -> Result<worth_signal::facade::NodeEvaluationResult, String> {
        Ok(worth_signal::facade::NodeEvaluationResult::from_version(
            worth_signal::facade::AspectVersion::default(),
        ))
    }
}

fn install_dependency(source: &RuntimeBridgeRelationalSource) -> BridgeSemanticDependencyCandidate {
    let profile = source.authoritative_source_profile();
    let label = Arc::<str>::from(profile.adapter_semantic_identity());
    let authority = profile.runtime_instance_id();
    BridgeSemanticDependencyCandidate::admit(BridgeSemanticDependencyCandidateParts {
        source_installation_identity: label.clone(),
        source_basis: label.clone(),
        source_runtime_authority: authority,
        source_installation_generation: 1,
        source_authority_binding_identity: label.clone(),
        source_stage_identity: None,
        source_node_identity: Arc::from("touch-custody"),
        dependency_ordinal: 0,
        declared_graph_role: Arc::from("model"),
        graph_participation_identity: label.clone(),
        graph_adapter_identity: label,
        source_record_identity: None,
        observation_record_identity: None,
        contract: name_contract(),
        projection_mask: AspectMask::<ProjectionMask>::whole_aspect(),
        binding: name_binding(),
        locality: BridgeSemanticLocality::ManagedSourceRecord,
        relevant_changes: vec![AuthoritativeAspectChangeKind::FieldSet],
    })
    .unwrap()
}

//! An agent proposes, a human approves, and a fork is promoted.
//!
//! This is the target Semantic Git surface. `semantic_git_contract` supplies
//! the signatures until the Query host ships them, and its test compiles this
//! file unchanged.
use semantic_git_contract::*;

pub struct MySchema;
pub struct MyApp;
pub struct MyAppV2;

impl InstallableProgram for MyApp {
    type Schema = MySchema;
}
impl InstallableProgram for MyAppV2 {
    type Schema = MySchema;
}

#[derive(Clone, Copy)]
pub struct Redline;
impl Edit<MyApp> for Redline {}
impl CorrectiveEdit<MySchema> for Redline {}

/// Inputs an application already holds when the workflow starts.
pub struct WorkflowInputs {
    pub scope: RequestScope,
    pub migration_plan: MigrationPlan<MyApp, MyAppV2>,
    pub edit: Redline,
    pub fix_op: Redline,
    pub commit_ref: HistoryRefValue,
    pub bad_ref: HistoryRefValue,
    pub edit_key: IdempotencyKey,
    pub propose_key: IdempotencyKey,
    pub fresh_propose_key: IdempotencyKey,
    pub settle_key: IdempotencyKey,
    pub fresh_settle_key: IdempotencyKey,
    pub pick_key: IdempotencyKey,
    pub rev_key: IdempotencyKey,
}

#[derive(Debug)]
pub enum AppError {
    Name(NameDenial),
    Merge(MergeDenial),
}
impl From<NameDenial> for AppError {
    fn from(denial: NameDenial) -> Self {
        Self::Name(denial)
    }
}
impl From<MergeDenial> for AppError {
    fn from(denial: MergeDenial) -> Self {
        Self::Merge(denial)
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Name(denial) => denial.fmt(formatter),
            Self::Merge(denial) => denial.fmt(formatter),
        }
    }
}

pub fn agent_and_approver_workflow(
    prod_home: &Home<MyApp>,
    agent_principal: &Principal,
    agent: &Session<'_, MyApp>,
    agent_auth: &AuthContext,
    approver: &Session<'_, MyApp>,
    admin: &Session<'_, MyApp>,
    inputs: WorkflowInputs,
) -> Result<(), AppError> {
    let WorkflowInputs {
        scope,
        migration_plan,
        edit,
        fix_op,
        commit_ref,
        bad_ref,
        edit_key,
        propose_key,
        fresh_propose_key,
        settle_key,
        fresh_settle_key,
        pick_key,
        rev_key,
    } = inputs;

    // === 1. Whole-Home fork: no prod provider is called, no prod clock is read ===
    let sandbox: Fork<MyApp, Sandboxed, Promotable> = agent.branches().fork_environment(
        ForkSpec::sandbox("agent/test-migration-42")
            .origin(ForkOrigin::AtTag(TagName::new("release/v12")?))
            .clock_frozen_at_origin()
            .outbound(OutboundPosture::Captured)
            .lease(BranchLease::hours(4)),
    )?;
    let sandbox_session = sandbox.session(agent_principal, &scope)?;
    let _captured = sandbox.captured_outbound(&sandbox_session)?;
    drop(sandbox_session); // The session borrows the fork that is consumed next.

    // A dry run can never be promoted, and a refusal returns the V1 fork intact.
    let (v2_fork, dry_run): (Fork<MyAppV2, Sandboxed, DryRunOnly>, MigrationDryRunReport) =
        match sandbox.into_dry_run::<MyAppV2>(agent_auth, migration_plan) {
            Ok(ok) => ok,
            Err((v1_sandbox_intact, denial)) => {
                let _ = v1_sandbox_intact.discard(agent_auth);
                return Err(denial.into());
            }
        };
    let _plan_digest = dry_run.plan_digest; // Checked again when prod migrates.
    v2_fork.discard(agent_auth).map_err(|(_fork, d)| d)?;

    // === 2. Protected branch, agent proposal, owned conflicts, bound approval ===
    let main = prod_home.branches().product(&ProductName::main())?;
    admin.branches().set_protection(
        &main,
        BranchProtection::protected()
            .forbid_direct_writes()
            .forbid_delete()
            .require_merge_ability(ApproveMerge),
    )?;

    let head = agent.branches().observe(&main)?;
    let head_ref: HistoryRefValue = agent.branches().disclose_head(&main, &head)?;
    let branch = agent.branches().create_branch(
        &main,
        BranchName::new("counsel/redline-1")?,
        head.revision,
    )?;
    agent.on_branch(&branch).mutate(edit, edit_key)?;

    let branch_head = agent.branches().observe(&branch)?;
    let branch_ref = agent.branches().disclose_head(&branch, &branch_head)?;
    let _diff_page = agent
        .branches()
        .diff(&head_ref, &branch_ref)?
        .page(None, 100)?;
    let _preview: MergePreview<MySchema> = agent.branches().preview_merge(&main, &branch)?;

    // Proposing never settles a protected branch.
    let proposal: MergeProposal<MySchema> = match agent.branches().propose_merge(
        &main,
        head.revision,
        &branch,
        MergeOptions::default(),
        propose_key,
    )? {
        ProposeOutcome::AlreadyCurrent { .. } => return Ok(()),
        ProposeOutcome::Proposed(proposal) => proposal,
        ProposeOutcome::Conflicted(open_session) => {
            resolve_conflicts(agent, open_session, fix_op)?.submit_proposal(agent)?
        }
    };

    // The approver settles exactly the digest they reviewed.
    let packet: ReviewPacket = approver.branches().review_packet(proposal.id())?;
    let rev1: ProductRevision = match approver.branches().approve_merge(
        &main,
        proposal.id(),
        packet.digest(),
        head.revision,
        settle_key,
    ) {
        Ok(rev) => rev,
        Err((retained_proposal, MergeDenial::Moved { current_revision })) => {
            // The target advanced: propose, review and approve against its new head.
            let _old_id = retained_proposal.id();
            let fresh_proposal = match agent.branches().propose_merge(
                &main,
                current_revision,
                &branch,
                MergeOptions::default(),
                fresh_propose_key,
            )? {
                ProposeOutcome::Proposed(proposal) => proposal,
                ProposeOutcome::AlreadyCurrent { .. } => return Ok(()),
                ProposeOutcome::Conflicted(session) => {
                    return Err(MergeDenial::RequiresResolution(session.id()).into());
                }
            };
            let fresh_packet = approver.branches().review_packet(fresh_proposal.id())?;
            approver
                .branches()
                .approve_merge(
                    &main,
                    fresh_proposal.id(),
                    fresh_packet.digest(),
                    current_revision,
                    fresh_settle_key,
                )
                .map_err(|(_proposal, d)| d)?
        }
        Err((retained_proposal, denial)) if denial.is_transient_retryable() => {
            // The same revision, digest and key settle at most once.
            approver
                .branches()
                .approve_merge(
                    &main,
                    retained_proposal.id(),
                    packet.digest(),
                    head.revision,
                    settle_key,
                )
                .map_err(|(_proposal, d)| d)?
        }
        Err((_retained_proposal, denial)) => return Err(denial.into()),
    };

    // === 3. Directed cherry-pick (rev1 -> rev2), compensating revert (rev2 -> rev3) ===
    let rev2: ProductRevision = approver
        .branches()
        .cherry_pick(
            &main,
            rev1,
            &commit_ref,
            CherryPickParent::Single,
            CherryPickOptions::default(),
            pick_key,
        )?
        .settled_revision();
    let rev3: ProductRevision = approver
        .branches()
        .revert_commit(
            &main,
            rev2,
            &bad_ref,
            CherryPickParent::Single,
            RevertOptions::default(),
            rev_key,
        )?
        .settled_revision();

    // === 4. Promotion: settled, definitely refused, or unknown ===
    let staging: Fork<MyApp, Sandboxed, Promotable> = agent
        .branches()
        .fork_environment(ForkSpec::sandbox("staging/import"))?;
    let promo_key: PromotionKey =
        approver
            .branches()
            .allocate_promotion_key(&staging, &ProductName::main(), rev3)?;
    match approver.branches().promote_from_fork(
        &staging,
        &ProductName::main(),
        rev3,
        MergeOptions::default(),
        promo_key,
    ) {
        Ok(settled) => {
            let _rev4: ProductRevision = settled.settled_revision();
            staging.discard(agent_auth).map_err(|(_fork, d)| d)?;
        }
        Err(denial) if denial.is_definite_pre_settlement_refusal() => {
            // Nothing settled: keep the fork to inspect or retry.
            let _retained_for_retry: (Fork<MyApp, Sandboxed, Promotable>, MergeDenial) =
                (staging, denial);
            return Ok(());
        }
        Err(_unknown_reply_fate) => {
            // The destination alone knows, with or without the fork.
            staging.discard(agent_auth).map_err(|(_fork, d)| d)?;
            let _recovered_fate: PromotionFate =
                approver.branches().recover_promotion(promo_key)?;
        }
    }
    Ok(())
}

/// Each conflict is owned, so the session stays free to resolve it.
fn resolve_conflicts(
    agent: &Session<'_, MyApp>,
    mut open_session: MergeSession<MySchema, Open>,
    fix_op: Redline,
) -> Result<MergeSession<MySchema, Resolved>, AppError> {
    while let Some(conflict) = open_session.next_unresolved(agent)? {
        match conflict {
            UnresolvedConflict::Field(field) => {
                open_session.resolve_field(agent, field.take_source())?
            }
            UnresolvedConflict::Set(set) => open_session.resolve_set(agent, set.keep_member())?,
            UnresolvedConflict::Naming(naming) => open_session.resolve_naming(
                agent,
                naming.adopt_posture(NamingResolutionPosture::KeepSourceLineage),
            )?,
            UnresolvedConflict::EndpointRetired(endpoint) => {
                open_session.resolve_endpoint(agent, endpoint.drop_dangling_reference())?
            }
            UnresolvedConflict::Invariant(invariant) => {
                open_session.resolve_invariant(agent, invariant.apply_corrective_edit(fix_op))?
            }
            UnresolvedConflict::Lifecycle(lifecycle) => {
                open_session.resolve_lifecycle(agent, lifecycle.keep_modified())?
            }
            UnresolvedConflict::Capability(capability) => {
                return Err(capability.into_denial().into());
            }
        }
    }
    Ok(open_session.seal(agent)?)
}

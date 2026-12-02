//! An agent proposes, a human approves, and a fork is promoted.
//!
//! The Semantic Git workflow on the shipped `worth-query-host` facade, for any
//! program `P` whose successor `Next` a dry run tries. The
//! `worth-query-court-decl-host-macros` court compiles this file unchanged and
//! instantiates it for a real program.
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal as Principal, WorthQueryRequestScope as RequestScope,
};
use worth_query_host::facade::branches::{
    BranchDenial, BranchName, BranchProtection, BranchRequestKey, CherryPickOptions,
    CherryPickParent, ConflictSubject, MergeProposal, MergeSession, NamingResolutionPosture, Open,
    PatchOutcome, PreviewOutcome, ProductRevision, PromotionFate, ProposeOutcome, RefSpec,
    Resolved, TagName,
};
use worth_query_host::facade::forks::{
    AuthContext, BranchLease, DryRunOnly, Fork, ForkDenial, ForkOrigin, ForkSpec,
    MigrationDryRunReport, MigrationPlan, OutboundPosture, Promotable, RosteredSuccessor,
    Sandboxed,
};
use worth_query_host::facade::{Disposition, Reportable, RetryHint};
use worth_query_host::{InstallableProgram, Session};

/// Inputs an application already holds when the workflow starts.
pub struct WorkflowInputs<P: InstallableProgram, Next: InstallableProgram> {
    pub scope: RequestScope,
    pub migration_plan: MigrationPlan<P, Next>,
    pub commit_ref: RefSpec,
    pub bad_ref: RefSpec,
    pub propose_key: BranchRequestKey,
    pub fresh_propose_key: BranchRequestKey,
    pub settle_key: BranchRequestKey,
    pub fresh_settle_key: BranchRequestKey,
}

#[derive(Debug)]
pub enum AppError {
    Fork(ForkDenial),
    Branch(BranchDenial),
    /// The application's own edit refused.
    Edit(String),
}
impl From<ForkDenial> for AppError {
    fn from(denial: ForkDenial) -> Self {
        Self::Fork(denial)
    }
}
impl From<BranchDenial> for AppError {
    fn from(denial: BranchDenial) -> Self {
        Self::Branch(denial)
    }
}

pub fn agent_and_approver_workflow<P, Next, Redline>(
    agent_principal: &Principal<P::Schema>,
    agent: &Session<'_, P>,
    approver: &Session<'_, P>,
    admin: &Session<'_, P>,
    redline: Redline,
    inputs: WorkflowInputs<P, Next>,
) -> Result<(), AppError>
where
    P: InstallableProgram<Schema: Send + Sync> + Send + Sync + 'static,
    Next: RosteredSuccessor<P>,
    Redline: FnOnce(&Session<'_, P>) -> Result<(), AppError>,
{
    let WorkflowInputs {
        scope,
        migration_plan,
        commit_ref,
        bad_ref,
        propose_key,
        fresh_propose_key,
        settle_key,
        fresh_settle_key,
    } = inputs;
    let agent_auth = AuthContext::new(agent_principal, &scope);

    // === 1. Whole-Home fork: no prod provider is called, no prod clock is read ===
    let release = TagName::try_new("release/v12").map_err(BranchDenial::Name)?;
    let sandbox: Fork<P, Sandboxed, Promotable> = agent.branches().fork_environment(
        ForkSpec::sandbox("agent/test-migration-42")
            .origin(ForkOrigin::AtTag(release))
            .clock_frozen_at_origin()
            .outbound(OutboundPosture::Captured)
            .lease(BranchLease::hours(4)),
    )?;
    let sandbox_session = sandbox.session(agent_principal, &scope)?;
    let _captured = sandbox.captured_outbound(&sandbox_session)?;
    drop(sandbox_session); // The session borrows the fork that is consumed next.

    // A dry run can never be promoted. A refusal returns the predecessor fork
    // while its program is still known.
    let (v2_fork, dry_run): (Fork<Next, Sandboxed, DryRunOnly>, MigrationDryRunReport) =
        match sandbox.into_dry_run::<Next>(&agent_auth, migration_plan) {
            Ok(ok) => ok,
            Err((v1_sandbox, denial)) => {
                if let Some(v1_sandbox) = v1_sandbox {
                    let _ = v1_sandbox.discard(&agent_auth);
                }
                return Err(denial.into());
            }
        };
    let _plan_digest = dry_run.plan_digest; // Checked again when prod migrates.
    v2_fork.discard(&agent_auth).map_err(|(_fork, d)| d)?;

    // === 2. Protected branch, agent proposal, owned conflicts, bound approval ===
    let main = admin.branch();
    admin.branches().set_protection(
        main,
        BranchProtection::protected()
            .forbid_direct_writes()
            .forbid_delete()
            .require_merge_ability(),
    )?;

    let head = agent.branches().observe(main)?;
    let head_ref = RefSpec::History(agent.branches().disclose_head(main)?);
    let branch = agent
        .branches()
        .create_branch(
            main,
            &BranchName::new("counsel/redline-1")?,
            head.revision(),
        )?
        .branch();
    redline(&agent.clone().on_branch(branch))?;

    let branch_ref = RefSpec::History(agent.branches().disclose_head(branch)?);
    let diff = agent.branches().diff(&head_ref, &branch_ref)?;
    let _first_page = diff.page(None, 100);
    let _preview: PreviewOutcome = agent.branches().preview_merge(main, branch)?;

    // Proposing never settles a protected branch.
    let proposal: MergeProposal<P::Schema> =
        match agent
            .branches()
            .propose_merge(main, head.revision(), branch, propose_key)?
        {
            ProposeOutcome::AlreadyCurrent { .. } => return Ok(()),
            ProposeOutcome::Proposed(proposal) => proposal,
            ProposeOutcome::Conflicted(open_session) => resolve_conflicts(agent, open_session)?
                .submit_proposal(agent)
                .map_err(|(_session, d)| d)?,
            // A record's life, a relation or a hidden field: no side settles it.
            ProposeOutcome::Unresolvable(_preview) => {
                return Err(BranchDenial::ConflictNotResolvable.into());
            }
            // The key's review moved on: resume it by id instead.
            ProposeOutcome::Resumed(_review) => return Err(BranchDenial::RequestKeyReused.into()),
        };

    // The reviewed proposal can travel to another Home with its digest.
    let _archive = approver.branches().export_review_archive(proposal.id())?;

    // The approver settles exactly the digest they reviewed.
    let packet = approver.branches().review_packet(proposal.id())?;
    let approve = |proposal: &MergeProposal<P::Schema>, digest, expected, key| {
        approver
            .branches()
            .approve_merge(main, proposal, digest, expected, key)
    };
    let rev1: ProductRevision = match approve(
        &proposal,
        packet.digest(),
        head.revision(),
        settle_key.clone(),
    ) {
        Ok(approved) => approved.settled_revision(),
        Err(BranchDenial::ReviewedTargetMoved { current }) => {
            // The target advanced: propose, review and approve against its new head.
            let fresh_proposal =
                match agent
                    .branches()
                    .propose_merge(main, current, branch, fresh_propose_key)?
                {
                    ProposeOutcome::Proposed(proposal) => proposal,
                    ProposeOutcome::AlreadyCurrent { .. } => return Ok(()),
                    _ => return Err(BranchDenial::ConflictNotResolvable.into()),
                };
            let fresh_packet = approver.branches().review_packet(fresh_proposal.id())?;
            approve(
                &fresh_proposal,
                fresh_packet.digest(),
                current,
                fresh_settle_key,
            )?
            .settled_revision()
        }
        Err(denial) if denial.disposition() == Disposition::Retry(RetryHint::AfterBackoff) => {
            // The same revision, digest and key settle at most once.
            approve(&proposal, packet.digest(), head.revision(), settle_key)?.settled_revision()
        }
        Err(denial) => return Err(denial.into()),
    };

    // === 3. Directed cherry-pick (rev1 -> rev2), compensating revert (rev2 -> rev3) ===
    let picked = approver.branches().cherry_pick(
        main,
        rev1,
        &commit_ref,
        CherryPickParent::Single,
        CherryPickOptions::default(),
    )?;
    let rev2 = moved_to(picked, rev1)?;
    let reverted =
        approver
            .branches()
            .revert_commit(main, rev2, &bad_ref, CherryPickParent::Single)?;
    let rev3 = moved_to(reverted, rev2)?;

    // === 4. Promotion: settled, or its fate learned from the destination alone ===
    let staging: Fork<P, Sandboxed, Promotable> = agent
        .branches()
        .fork_environment(ForkSpec::sandbox("staging/import"))?;
    let promo_key = approver
        .branches()
        .allocate_promotion_key(&staging, main, rev3)?;
    match approver
        .branches()
        .promote_from_fork(&staging, main, rev3, promo_key)
    {
        Ok(settled) => {
            let _rev4: ProductRevision = settled.settled_revision();
            staging.discard(&agent_auth).map_err(|(_fork, d)| d)?;
        }
        // Refused or lost: the destination alone knows, with or without the fork.
        Err(_refused_or_lost) => match approver.branches().recover_promotion(promo_key)? {
            PromotionFate::Settled(_) | PromotionFate::NotCommitted => {
                staging.discard(&agent_auth).map_err(|(_fork, d)| d)?;
            }
            // Nothing landed yet: keep the fork to retry under the same key.
            PromotionFate::Pending => {
                let _retained_for_retry = staging;
            }
        },
    }
    Ok(())
}

/// The revision a pick or revert moved the target to, or the one it stayed at.
fn moved_to(outcome: PatchOutcome, before: ProductRevision) -> Result<ProductRevision, AppError> {
    match outcome {
        PatchOutcome::Applied { revision, .. } => Ok(revision),
        PatchOutcome::AlreadyApplied => Ok(before),
        PatchOutcome::Conflicted(_preview) => Err(BranchDenial::ConflictNotResolvable.into()),
    }
}

/// Each conflict is owned, so the session stays free to resolve it.
fn resolve_conflicts<P: InstallableProgram>(
    agent: &Session<'_, P>,
    mut open_session: MergeSession<P::Schema, Open>,
) -> Result<MergeSession<P::Schema, Resolved>, AppError> {
    while let Some(conflict) = open_session.next_unresolved(agent)? {
        let naming = matches!(
            conflict.conflict().subject(),
            ConflictSubject::Naming { .. }
        );
        if naming {
            let lineage = conflict.naming(NamingResolutionPosture::KeepSourceLineage)?;
            open_session.resolve_naming(agent, lineage)?;
        } else {
            open_session.resolve_field(agent, conflict.take_source()?)?;
        }
    }
    Ok(open_session.seal(agent).map_err(|(_open, d)| d)?)
}

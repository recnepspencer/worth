//! The installed projection: one admitted head move at a time, judged by every
//! cross-branch invariant before the move can publish.
use super::entry;
use super::head_rows::ProjectedHeadLoader;
use super::validated::ValidatedCommits;
use std::collections::HashMap;
use std::panic::RefUnwindSafe;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use worth_query_declaration::facade::cross_branch_projection::{
    BranchContributionSet, ContributingBranch, CrossBranchGlobal, CrossBranchInvariantRefusal,
    CrossBranchProjectionChange, EntityId, WorthCrossBranchProjectionSpec,
    WorthQueryCrossBranchInvariant,
};
use worth_relational::facade::history::{BranchId, CommitId};
use worth_runtime_world::facade::{
    CompositeCommitIdentity, CrossBranchHeads, HeadMove, HeadMoveDenial, HeadMovePlan,
    RuntimeWorldHeadMoveProvider, WorldHeadMove, WorldHeadMoveFate, WorldHeadMoveKind,
    WorldHeadMovePlan, WorldHeadMoveRefusal,
};

type Key<P> = <P as WorthCrossBranchProjectionSpec>::Key;
type Contribution<P> = <P as WorthCrossBranchProjectionSpec>::Contribution;
type Output<P> = <P as WorthCrossBranchProjectionSpec>::Output;
pub(crate) type CrossBranchProjectionHeads<P> =
    CrossBranchHeads<BranchId, CompositeCommitIdentity, Key<P>, Contribution<P>>;
/// One touched entity's mapped contribution after a commit.
pub(crate) type MappedEntity<P> = (EntityId, Option<(Key<P>, Contribution<P>)>);
type Plan<P> = HeadMovePlan<BranchId, CompositeCommitIdentity, Key<P>, Contribution<P>>;

/// A judgment over one global revision.
pub(crate) type GlobalJudge<'a> =
    dyn FnMut(&CrossBranchGlobal<'_>) -> Result<(), CrossBranchInvariantRefusal> + Send + 'a;

/// Opens the global revision a head move is judged against.
pub trait CrossBranchGlobalPort: std::fmt::Debug + Send + Sync + RefUnwindSafe {
    /// Judges at one global revision. Implementations may judge on another
    /// thread, outside the caller's execution lease.
    fn with_global(&self, judge: &mut GlobalJudge<'_>) -> Result<(), CrossBranchInvariantRefusal>;
}

trait ErasedInvariant<P: WorthCrossBranchProjectionSpec>: Send + Sync + RefUnwindSafe {
    fn admit(
        &self,
        changes: &[CrossBranchProjectionChange<Key<P>, Output<P>>],
        global: &CrossBranchGlobal<'_>,
    ) -> Result<(), CrossBranchInvariantRefusal>;
}

impl<P, I> ErasedInvariant<P> for I
where
    P: WorthCrossBranchProjectionSpec,
    I: WorthQueryCrossBranchInvariant<Projection = P> + RefUnwindSafe,
{
    fn admit(
        &self,
        changes: &[CrossBranchProjectionChange<Key<P>, Output<P>>],
        global: &CrossBranchGlobal<'_>,
    ) -> Result<(), CrossBranchInvariantRefusal> {
        WorthQueryCrossBranchInvariant::admit(self, changes, global)
    }
}

struct State<P: WorthCrossBranchProjectionSpec> {
    /// `None` until the Home installs the projection from its live heads.
    heads: Option<CrossBranchProjectionHeads<P>>,
    /// Commits mapped once at validation, kept until each publishes.
    validated: ValidatedCommits<Vec<MappedEntity<P>>>,
}

/// A projection and its invariants, installed on one Home.
pub struct WorthQueryCrossBranchProjection<P: WorthCrossBranchProjectionSpec> {
    state: Mutex<State<P>>,
    invariants: Vec<Box<dyn ErasedInvariant<P>>>,
    global: std::sync::OnceLock<Arc<dyn CrossBranchGlobalPort>>,
    loader: std::sync::OnceLock<ProjectedHeadLoader>,
    this: Weak<Self>,
}

impl<P: WorthCrossBranchProjectionSpec> std::fmt::Debug for WorthQueryCrossBranchProjection<P> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryCrossBranchProjection")
            .field("invariants", &self.invariants.len())
            .finish_non_exhaustive()
    }
}

/// Collects the invariants installed with one projection.
pub struct CrossBranchInvariants<P: WorthCrossBranchProjectionSpec>(
    Vec<Box<dyn ErasedInvariant<P>>>,
);

impl<P: WorthCrossBranchProjectionSpec> Default for CrossBranchInvariants<P> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<P: WorthCrossBranchProjectionSpec> CrossBranchInvariants<P> {
    #[must_use]
    pub fn with<I>(mut self, invariant: I) -> Self
    where
        I: WorthQueryCrossBranchInvariant<Projection = P> + RefUnwindSafe,
    {
        self.0.push(Box::new(invariant));
        self
    }
}

impl<P: WorthCrossBranchProjectionSpec> WorthQueryCrossBranchProjection<P> {
    /// Declares the projection when its Home's program is configured. It
    /// judges nothing until the opened Home installs it from its heads.
    pub fn declare(invariants: CrossBranchInvariants<P>) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            state: Mutex::new(State {
                heads: None,
                validated: ValidatedCommits::default(),
            }),
            invariants: invariants.0,
            global: std::sync::OnceLock::new(),
            loader: std::sync::OnceLock::new(),
            this: this.clone(),
        })
    }

    /// Installs heads rebuilt from every live branch, the Home's global
    /// revision and the loader of heads selected later. Refused if already
    /// installed.
    pub fn install(
        &self,
        heads: CrossBranchProjectionHeads<P>,
        global: Arc<dyn CrossBranchGlobalPort>,
        loader: ProjectedHeadLoader,
    ) -> Result<(), CrossBranchInvariantRefusal> {
        let mut state = self.state();
        if state.heads.is_some()
            || self.global.set(global).is_err()
            || self.loader.set(loader).is_err()
        {
            return Err(CrossBranchInvariantRefusal {
                code: "cross_branch_already_installed",
                detail: "the projection is already installed on a Home".to_owned(),
            });
        }
        state.heads = Some(heads);
        Ok(())
    }

    /// Judges a proposed commit before Relational writes it, and keeps its
    /// mapped entities for the head move that publishes it.
    pub fn check_commit(
        &self,
        branch: &BranchId,
        commit: CommitId,
        mapped: Vec<MappedEntity<P>>,
    ) -> Result<(), CrossBranchInvariantRefusal> {
        let mut state = self.state();
        // Before installation the installing rebuild observes this commit.
        let Some(heads) = state.heads.as_mut() else {
            return Ok(());
        };
        let plan = heads
            .plan_commit(branch, None, mapped.iter().cloned(), |_, mapped| {
                mapped.clone()
            })
            .map_err(denial)?;
        let judged = self.judge(heads, &plan);
        heads.abandon(plan);
        judged?;
        state.validated.keep(branch, commit, mapped);
        Ok(())
    }

    /// The current Home-wide count of branches referencing `key`.
    pub fn referenced_by(&self, key: &Key<P>) -> usize {
        self.state()
            .heads
            .as_ref()
            .map_or(0, |heads| heads.reachability().referenced_by(key))
    }

    fn plan(
        &self,
        state: &mut State<P>,
        head_move: &WorldHeadMove,
    ) -> Result<Plan<P>, HeadMoveDenial> {
        let heads = state
            .heads
            .as_mut()
            .ok_or(HeadMoveDenial::RebuildRequired)?;
        let branch = head_move.branch.clone();
        let head = head_move.head.clone();
        match (&head_move.kind, head) {
            (WorldHeadMoveKind::Commit { relational }, Some(head)) => {
                let mapped = relational
                    .and_then(|commit| state.validated.find(&branch, commit))
                    .unwrap_or_default();
                heads.plan_commit(&branch, Some(head), mapped, |_, mapped| mapped.clone())
            }
            (WorldHeadMoveKind::Navigate | WorldHeadMoveKind::AdoptRoot, Some(head)) => {
                heads.plan(HeadMove::Select { branch, head })
            }
            (WorldHeadMoveKind::Fork { parent }, Some(head)) => heads.plan(HeadMove::Fork {
                parent: parent.clone(),
                branch,
                head,
            }),
            (WorldHeadMoveKind::Root, Some(head)) => heads.plan(HeadMove::Root { branch, head }),
            _ => heads.plan(HeadMove::Retire { branch }),
        }
    }

    fn judge(
        &self,
        heads: &CrossBranchProjectionHeads<P>,
        plan: &Plan<P>,
    ) -> Result<(), CrossBranchInvariantRefusal> {
        if self.invariants.is_empty() {
            return Ok(());
        }
        let Some(port) = self.global.get() else {
            return Err(denial(HeadMoveDenial::RebuildRequired));
        };
        port.with_global(&mut |global| {
            let changes: Vec<_> = plan
                .changed_keys()
                .map(|key| CrossBranchProjectionChange {
                    key: key.clone(),
                    before: reduce::<P>(key, heads.contributions(key), global),
                    after: reduce::<P>(key, heads.planned_contributions(plan, key), global),
                })
                .collect();
            self.invariants
                .iter()
                .try_for_each(|invariant| invariant.admit(&changes, global))
        })
    }

    /// Maps the head a move selects if it was retained before installation,
    /// such as an undo target committed before the Home reopened. Reads run
    /// without holding the projection, which commits judge under.
    fn retain_selected(
        &self,
        head_move: &WorldHeadMove,
    ) -> Result<(), CrossBranchInvariantRefusal> {
        let (Some(head), Some(basis)) = (&head_move.head, &head_move.selected) else {
            return Ok(());
        };
        let known = self
            .state()
            .heads
            .as_ref()
            .is_none_or(|heads| heads.is_retained(head));
        let Some(loader) = self.loader.get().filter(|_| !known) else {
            return Ok(());
        };
        let selection = loader.load::<P>(basis)?;
        if let Some(heads) = self.state().heads.as_mut() {
            heads.retain(head.clone(), selection);
        }
        Ok(())
    }

    fn settle(&self, plan: Plan<P>, fate: WorldHeadMoveFate, commit: Option<CommitId>) {
        let mut state = self.state();
        if let (WorldHeadMoveFate::Published, Some(commit)) = (fate, commit) {
            state.validated.published(plan.branch(), commit);
        }
        let Some(heads) = state.heads.as_mut() else {
            return;
        };
        match fate {
            WorldHeadMoveFate::Published => drop(heads.install(plan)),
            WorldHeadMoveFate::ProvenNoEffect => heads.abandon(plan),
            WorldHeadMoveFate::Unresolved => heads.poison(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State<P>> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl<P: WorthCrossBranchProjectionSpec> RuntimeWorldHeadMoveProvider
    for WorthQueryCrossBranchProjection<P>
where
    P: Send + Sync + 'static,
{
    fn admit(
        &self,
        head_move: &WorldHeadMove,
    ) -> Result<Box<dyn WorldHeadMovePlan>, WorldHeadMoveRefusal> {
        self.retain_selected(head_move).map_err(refusal)?;
        let mut state = self.state();
        let plan = self
            .plan(&mut state, head_move)
            .map_err(|cause| refusal(denial(cause)))?;
        let heads = state
            .heads
            .as_mut()
            .expect("a planned move has installed heads");
        if let Err(cause) = self.judge(heads, &plan) {
            heads.abandon(plan);
            return Err(refusal(cause));
        }
        let entry = entry::encode::<Key<P>>(plan.reachability());
        let owner = self.this.upgrade().expect("an admitting provider is alive");
        let commit = match head_move.kind {
            WorldHeadMoveKind::Commit { relational } => relational,
            _ => None,
        };
        Ok(Box::new(AdmittedPlan {
            owner,
            plan: Some(plan),
            entry,
            commit,
        }))
    }
}

struct AdmittedPlan<P: WorthCrossBranchProjectionSpec> {
    owner: Arc<WorthQueryCrossBranchProjection<P>>,
    plan: Option<Plan<P>>,
    entry: Vec<u8>,
    commit: Option<CommitId>,
}

impl<P: WorthCrossBranchProjectionSpec> std::fmt::Debug for AdmittedPlan<P> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AdmittedPlan")
            .finish_non_exhaustive()
    }
}

impl<P: WorthCrossBranchProjectionSpec + Send + Sync + 'static> WorldHeadMovePlan
    for AdmittedPlan<P>
{
    fn entry(&self) -> Vec<u8> {
        self.entry.clone()
    }

    fn settle(mut self: Box<Self>, fate: WorldHeadMoveFate) {
        if let Some(plan) = self.plan.take() {
            self.owner.settle(plan, fate, self.commit);
        }
    }
}

fn reduce<P: WorthCrossBranchProjectionSpec>(
    key: &Key<P>,
    contributions: Vec<(BranchId, Contribution<P>)>,
    global: &CrossBranchGlobal<'_>,
) -> Option<Output<P>> {
    if contributions.is_empty() {
        return None;
    }
    let mut labels = HashMap::new();
    let labelled: Vec<_> = contributions
        .into_iter()
        .map(|(branch, value)| {
            let next = labels.len() as u64;
            let label = *labels.entry(branch).or_insert(next);
            (ContributingBranch::labelled(label), value)
        })
        .collect();
    Some(P::reduce_key(
        key,
        &BranchContributionSet::new(&labelled),
        global,
    ))
}

fn denial(cause: HeadMoveDenial) -> CrossBranchInvariantRefusal {
    let (code, detail) = match cause {
        HeadMoveDenial::EpochConflict => {
            ("substrate_epoch_conflict", "another head move is settling")
        }
        HeadMoveDenial::RebuildRequired => ("cross_branch_rebuild_required", "reopen the Home"),
        _ => (
            "cross_branch_inconsistent",
            "the head move does not match the installed heads",
        ),
    };
    CrossBranchInvariantRefusal {
        code,
        detail: detail.to_owned(),
    }
}

fn refusal(cause: CrossBranchInvariantRefusal) -> WorldHeadMoveRefusal {
    WorldHeadMoveRefusal {
        code: cause.code.into(),
        detail: cause.detail,
    }
}

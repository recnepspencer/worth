//! The installed projection: one admitted head move at a time, judged by every
//! cross-branch invariant before the move can publish.
use super::declared::{
    CrossBranchInvariants, CrossBranchKeyScope, ErasedInvariant, Key, ReclaimHandler,
};
use super::entry;
use super::head_rows::ProjectedHeadLoader;
pub(super) use super::reduction::reduce;
use super::validated::ValidatedCommits;
use std::panic::RefUnwindSafe;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use worth_query_declaration::facade::cross_branch_projection::{
    CrossBranchGlobal, CrossBranchInvariantRefusal, CrossBranchProjectionChange, EntityId,
    WorthCrossBranchProjectionSpec,
};
use worth_relational::facade::history::{BranchId, CommitId};
use worth_runtime_world::facade::{
    CompositeCommitIdentity, CrossBranchHeads, GlobalRelationalWorld, HeadMove, HeadMoveDenial,
    HeadMovePlan, RuntimeWorldHeadMoveProvider, WorldHeadMove, WorldHeadMoveFate,
    WorldHeadMoveKind, WorldHeadMovePlan, WorldHeadMoveRefusal,
};

type Contribution<P> = <P as WorthCrossBranchProjectionSpec>::Contribution;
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

    /// Whether this port reads exactly `world`.
    fn reads(&self, world: &GlobalRelationalWorld) -> bool;
}

pub(super) struct State<P: WorthCrossBranchProjectionSpec> {
    /// `None` until the Home installs the projection from its live heads.
    pub(super) heads: Option<CrossBranchProjectionHeads<P>>,
    /// The Home the heads were rebuilt on, withdrawn if it refuses them.
    pub(super) installed: Option<Installed>,
    /// Commits mapped once at validation, kept until each publishes.
    validated: ValidatedCommits<Vec<MappedEntity<P>>>,
}

/// The installing Home's global revision and head loader.
pub(super) struct Installed {
    pub(super) global: Arc<dyn CrossBranchGlobalPort>,
    loader: Arc<ProjectedHeadLoader>,
    /// Set once the Home's World admits head moves through the projection;
    /// until then no principal reads it.
    pub(super) admitting: bool,
}

/// A projection and its invariants, installed on one Home.
pub struct WorthQueryCrossBranchProjection<P: WorthCrossBranchProjectionSpec> {
    pub(super) state: Mutex<State<P>>,
    invariants: Vec<Box<dyn ErasedInvariant<P>>>,
    pub(super) key_scope: Option<CrossBranchKeyScope<Key<P>>>,
    reclaim: Option<ReclaimHandler<P>>,
    pub(super) this: Weak<Self>,
}

impl<P: WorthCrossBranchProjectionSpec> std::fmt::Debug for WorthQueryCrossBranchProjection<P> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryCrossBranchProjection")
            .field("invariants", &self.invariants.len())
            .finish_non_exhaustive()
    }
}

impl<P: WorthCrossBranchProjectionSpec> WorthQueryCrossBranchProjection<P> {
    /// Declares the projection when its Home's program is configured. It
    /// judges nothing until the opened Home installs it from its heads.
    pub fn declare(declared: CrossBranchInvariants<P>) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            state: Mutex::new(State {
                heads: None,
                installed: None,
                validated: ValidatedCommits::default(),
            }),
            invariants: declared.invariants,
            key_scope: declared.key_scope,
            reclaim: declared.reclaim,
            this: this.clone(),
        })
    }

    /// Installs heads rebuilt from every live branch, the Home's global
    /// revision and the loader of heads selected later. Refused if already
    /// installed. It judges commits at once, but no principal reads it until
    /// `confirm_admitting`.
    pub fn install(
        &self,
        heads: CrossBranchProjectionHeads<P>,
        global: Arc<dyn CrossBranchGlobalPort>,
        loader: ProjectedHeadLoader,
    ) -> Result<(), CrossBranchInvariantRefusal> {
        let mut state = self.state();
        if state.heads.is_some() || state.installed.is_some() {
            return Err(CrossBranchInvariantRefusal {
                code: "cross_branch_already_installed",
                detail: "the projection is already installed on a Home".to_owned(),
            });
        }
        state.heads = Some(heads);
        state.installed = Some(Installed {
            global,
            loader: Arc::new(loader),
            admitting: false,
        });
        Ok(())
    }

    /// The Home's World now admits every head move through the projection.
    pub fn confirm_admitting(&self) {
        if let Some(installed) = self.state().installed.as_mut() {
            installed.admitting = true;
        }
    }

    /// The Home refused to admit through the projection: nothing of the
    /// install remains, and it may be installed again.
    pub fn withdraw_install(&self) {
        let mut state = self.state();
        state.heads = None;
        state.installed = None;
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
        let State {
            heads,
            installed,
            validated,
        } = &mut *state;
        // Before installation the installing rebuild observes this commit.
        let Some(heads) = heads.as_mut() else {
            return Ok(());
        };
        let plan = heads
            .plan_commit(branch, None, mapped.iter().cloned(), |_, mapped| {
                mapped.clone()
            })
            .map_err(denial)?;
        let judged = self.judge(heads, installed.as_ref(), &plan);
        heads.abandon(plan);
        judged?;
        validated.keep(branch, commit, mapped);
        Ok(())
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
        let head = head_move.head;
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
            (WorldHeadMoveKind::Fork { parent, inherits }, Some(head)) => {
                heads.plan(HeadMove::Fork {
                    parent: parent.clone(),
                    branch,
                    inherits: *inherits,
                    head,
                })
            }
            (WorldHeadMoveKind::Root, Some(head)) => heads.plan(HeadMove::Root { branch, head }),
            _ => heads.plan(HeadMove::Retire { branch }),
        }
    }

    fn judge(
        &self,
        heads: &CrossBranchProjectionHeads<P>,
        installed: Option<&Installed>,
        plan: &Plan<P>,
    ) -> Result<(), CrossBranchInvariantRefusal> {
        if self.invariants.is_empty() {
            return Ok(());
        }
        let Some(port) = installed.map(|installed| &installed.global) else {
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
        // A fork inherits its parent's head; its own head is new.
        let head = match &head_move.kind {
            WorldHeadMoveKind::Fork { inherits, .. } => Some(inherits),
            _ => head_move.head.as_ref(),
        };
        let (Some(head), Some(basis)) = (head, &head_move.selected) else {
            return Ok(());
        };
        let loader = {
            let state = self.state();
            let known = state
                .heads
                .as_ref()
                .is_none_or(|heads| heads.is_retained(head));
            let installed = state.installed.as_ref().filter(|_| !known);
            installed.map(|installed| Arc::clone(&installed.loader))
        };
        let Some(loader) = loader else {
            return Ok(());
        };
        let selection = loader.load::<P>(basis)?;
        if let Some(heads) = self.state().heads.as_mut() {
            heads.retain(*head, selection);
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
        let reclaimed = match fate {
            WorldHeadMoveFate::Published => heads.install(plan).unwrap_or_default(),
            WorldHeadMoveFate::ProvenNoEffect => return heads.abandon(plan),
            WorldHeadMoveFate::Unresolved => return heads.poison(),
        };
        let Some(reclaim) = self.reclaim.as_ref().filter(|_| !reclaimed.is_empty()) else {
            return;
        };
        // Told after the projection is released, so the handler may read it.
        drop(state);
        reclaimed.iter().for_each(reclaim);
    }

    pub(super) fn state(&self) -> MutexGuard<'_, State<P>> {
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
        let State {
            heads, installed, ..
        } = &mut *state;
        let heads = heads.as_mut().expect("a planned move has installed heads");
        if let Err(cause) = self.judge(heads, installed.as_ref(), &plan) {
            heads.abandon(plan);
            return Err(refusal(cause));
        }
        let entry = entry::encode(plan.reachability());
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

pub(super) fn denial(cause: HeadMoveDenial) -> CrossBranchInvariantRefusal {
    let (code, detail) = match cause {
        HeadMoveDenial::EpochConflict => {
            ("substrate_epoch_conflict", "another head move is settling")
        }
        HeadMoveDenial::RebuildRequired => ("cross_branch_rebuild_required", "reopen the Home"),
        HeadMoveDenial::KeyPinned => (
            "cross_branch_key_retiring",
            "a global record this move would reference is being deleted",
        ),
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

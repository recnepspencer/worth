//! An action previewed, never committed: admitted, written, fenced and
//! sealed exactly as [`super::act`] does one fresh attempt, every derived
//! output settled and every law, constraint and bound rule judged, then
//! inspected on the settled head in memory and dropped. Nothing reaches
//! the home: no WAL record, no LSN, no branch, no stored blob. A refusal
//! is the one the commit would have met. A preview may instead be kept
//! staged and published as settled, under an idempotency key too.

use std::sync::Arc;

use worth_home::CommitPreview;
use worth_id::BranchId;
use worth_query_decl::lowering::ProgramScope;
use worth_relational::{ReadView, Reader};
use worth_value::Timestamp;

use super::action::ActionRun;
use super::Draft;
use crate::home::Core;
use crate::read::{ReadHead, WorldRead};
use crate::Error;

/// Disclosed changes on the two pinned worlds, grouped by row and directed edge.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorldDiff {
    pub rows: Vec<crate::RowChange>,
    pub edges: Vec<crate::EdgeChange>,
}
impl WorldDiff {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.edges.is_empty()
    }
}

/// A published or proposed state. Inspection lends only the disclosed
/// read surface. A private settlement cannot escape as a published pin.
pub struct World<P> {
    source: Source<P>,
}

enum Source<P> {
    Published(ReadHead<P>),
    Proposed(Box<Candidate>),
}

struct Candidate {
    core: Arc<Core>,
    actor: Reader,
    preview: CommitPreview,
    deadline: Option<Timestamp>,
}

impl<P> World<P> {
    pub(crate) fn published(pin: ReadHead<P>) -> Self {
        Self {
            source: Source::Published(pin),
        }
    }

    /// Inspect this world under the opening principal and purpose. Check
    /// authority before lending an unpublished view and again on release.
    pub fn read<Q: crate::Read<P>>(&self, query: Q) -> Result<Q::Output, Error>
    where
        P: ProgramScope,
    {
        self.inspect(|world| Ok(world.read(query)?))
    }
    pub fn inspect<R>(
        &self,
        inspect: impl FnOnce(&WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        match &self.source {
            Source::Published(pin) => inspect(&WorldRead::lend(pin)),
            Source::Proposed(candidate) => {
                let Candidate {
                    core,
                    preview,
                    actor,
                    deadline,
                } = candidate.as_ref();
                let pin = ReadHead::previewed(
                    (core, preview.blobs().clone()),
                    core.preview_view(preview, *actor)?,
                    *actor,
                    worth_relational::AttemptScope::CommitPreview,
                );
                pin.release_preview(preview, *deadline, Ok(()))?;
                let answer = inspect(&WorldRead::lend(&pin));
                pin.release_preview(preview, *deadline, answer)
            }
        }
    }

    /// Disclosed row and edge changes from `earlier` to this world.
    pub fn diff(&self, earlier: &World<P>) -> Result<WorldDiff, Error> {
        self.inspect(|to| {
            earlier.inspect(|from| {
                Ok(WorldDiff {
                    rows: to.settled.row_changes(from.settled)?,
                    edges: to.settled.edge_changes(from.settled)?,
                })
            })
        })
    }
}

/// One settled action. Dropping it frees any reserved key and writes nothing.
#[must_use]
pub struct ProposedWorld<P, W = ()> {
    world: World<P>,
    branch: BranchId,
    written: W,
    publication: Option<Arc<super::DeliverySlot>>,
    views: Vec<ReadView>,
}

impl<P, W> std::ops::Deref for ProposedWorld<P, W> {
    type Target = World<P>;
    fn deref(&self) -> &World<P> {
        &self.world
    }
}

impl<P, W> ProposedWorld<P, W> {
    pub fn written(&self) -> &W {
        &self.written
    }
    pub fn branch(&self) -> BranchId {
        self.branch
    }

    /// Publish exactly once. The preview fence rejects any intervening
    /// movement. There is no action or retry loop on this path.
    pub fn publish(self) -> Result<W, Error> {
        let Source::Proposed(candidate) = self.world.source else {
            return Err(Error::release_unavailable());
        };
        let Candidate {
            core,
            preview,
            deadline,
            ..
        } = *candidate;
        let result = super::act::fresh(1, self.written, preview.publish())?;
        let refs: Vec<_> = self.views.iter().collect();
        let released = super::act::withheld(core.release_after(
            worth_home::ReleaseFence::Views(&refs),
            deadline,
            || Ok(result),
        ))?;
        Ok(super::record_delivery(
            self.publication.as_deref(),
            released,
        ))
    }
}

/// What [`crate::Session::with`] came to.
pub enum Proposal<P, W, R> {
    /// The action was drafted, settled once and inspected: `inspect`'s
    /// answer, and the settlement to publish.
    Settled(R, ProposedWorld<P, W>),
    /// A matching key answered with the stored identities before drafting.
    Answered(W),
}

impl<P, W> Proposal<P, W, ()> {
    /// Consume this settlement after inspecting its output and world.
    pub fn into_inspected<R>(
        self,
        inspect: impl FnOnce(W, &WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let (_, staged) = self.settled()?;
        staged.world.inspect(|head| inspect(staged.written, head))
    }

    /// Inspect a new settlement. A replay carries only its committed output.
    pub fn inspect<R>(
        self,
        inspect: impl FnOnce(&W, &WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<Proposal<P, W, R>, Error> {
        match self {
            Self::Settled((), staged) => {
                let answer = staged
                    .world
                    .inspect(|head| inspect(&staged.written, head))?;
                Ok(Proposal::Settled(answer, staged))
            }
            Self::Answered(written) => Ok(Proposal::Answered(written)),
        }
    }
}

impl<P, W, R> Proposal<P, W, R> {
    /// The inspected answer and the settlement when this call drafted one;
    /// a replay never has a staged transaction.
    pub fn settled(self) -> Result<(R, ProposedWorld<P, W>), Error> {
        match self {
            Self::Settled(inspected, staged) => Ok((inspected, staged)),
            // A key never answers with an execution.
            Self::Answered(_) => Err(Error::unsupported(
                "proposal",
                "a replay has no settlement; use Proposal::Answered",
            )),
        }
    }
}

pub(crate) struct Prepared<P, W>(Proposal<P, W, ()>, Option<super::Delivery>);

impl<P, W> From<(W, Option<super::Delivery>)> for Prepared<P, W> {
    fn from((acted, delivery): (W, Option<super::Delivery>)) -> Self {
        Self(Proposal::Answered(acted), delivery)
    }
}

/// Where a staged run hands what it settled, instead of publishing it.
pub(crate) struct Staging<'a, W, T, E> {
    /// Answers the one settled attempt, given what its draft answered and
    /// the view its writes were judged through, before either is released.
    pub(super) settle: &'a mut Settle<'a, W, T, E>,
    /// Receives every view the answer rests on.
    pub(super) views: &'a mut Vec<ReadView>,
}

type Settle<'a, W, T, E> =
    dyn FnMut(&ActionRun<'_>, W, CommitPreview, &ReadView) -> Result<T, E> + 'a;

/// Drafts and settles admitted `action` once, under no key.
pub(super) fn fresh<P: ProgramScope, A, W, T, E: From<Error>>(
    core: &Arc<Core>,
    resources: &P::Resources,
    (branch, actor): (BranchId, Reader),
    action: &ActionRun<'_>,
    write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, E>,
    staging: &mut Staging<'_, W, T, E>,
) -> Result<T, E> {
    let mut tx = core.open_tx(branch, actor)?;
    let view = tx.view().map_err(Error::from)?;
    let answer = action.release_after(core, Some(&view), || {
        let written = action.draft(core, (&mut tx, &view), resources, write)?;
        let preview = core.rel.preview_commit(tx).map_err(Error::from)?;
        (staging.settle)(action, written, preview, &view)
    })?;
    staging.views.push(view);
    Ok(answer)
}

/// A keyed settlement can answer before anything is drafted.
pub(crate) fn stage_action<P: ProgramScope, A: super::InstalledAction<P>>(
    core: &Arc<Core>,
    resources: &P::Resources,
    (branch, actor): (BranchId, Reader),
    publication: Option<Arc<super::DeliverySlot>>,
    run: super::Request<'_, A>,
) -> Result<Proposal<P, A::Made, ()>, A::Refusal> {
    run.require_ordinary::<P>()?;
    stage(core, (branch, actor), publication, |staging| {
        let subject = (run.subject, run.proof, None);
        super::act::act(
            core,
            resources,
            (branch, actor),
            subject,
            run.approved,
            run.plan.intent(),
            run.repeat,
            Some(super::Codec::identity()),
            &mut |draft: &mut Draft<'_, P, A>| {
                run.apply(draft, None, |draft, input| {
                    A::apply(draft, input, resources)
                })
            },
            Some(staging),
        )
    })
}

pub(crate) fn stage<P: ProgramScope, W, E: From<Error>>(
    core: &Arc<Core>,
    (branch, actor): (BranchId, Reader),
    publication: Option<Arc<super::DeliverySlot>>,
    perform: impl FnOnce(Staging<'_, W, Prepared<P, W>, E>) -> Result<Prepared<P, W>, E>,
) -> Result<Proposal<P, W, ()>, E> {
    let mut settle = |action: &ActionRun<'_>, written, preview: CommitPreview, view: &ReadView| {
        let world = World {
            source: Source::Proposed(Box::new(Candidate {
                core: core.clone(),
                actor,
                preview,
                deadline: action.deadline(&[view]).map_err(E::from)?,
            })),
        };
        let staged = ProposedWorld {
            world,
            branch,
            written,
            publication: publication.clone(),
            views: Vec::new(),
        };
        Ok(Prepared(Proposal::Settled((), staged), None))
    };
    let mut views = Vec::with_capacity(2);
    let staging = Staging {
        settle: &mut settle,
        views: &mut views,
    };
    let Prepared(mut prepared, delivery) = perform(staging)?;
    // Released through these; publishing releases through them again.
    if let Proposal::Settled(_, staged) = &mut prepared {
        staged.views = views;
    }
    Ok(super::record_delivery(
        publication.as_deref(),
        (prepared, delivery),
    ))
}

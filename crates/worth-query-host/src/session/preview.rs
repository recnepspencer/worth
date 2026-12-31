//! The zero-write preview door, [`Session::preview_act`], and the staged
//! one whose settlement is published as inspected.

use worth_authz::FreshAuthProof;
use worth_id::EntityId;
use worth_query_decl::{Action, Declares, WorthAction};

use super::Session;
use crate::read::PreviewSnapshot;
use crate::write::{Acted, Draft, PreparedPreview, Run, StagedPreview};
use crate::Error;

impl<P> Session<P> {
    /// Runs declared action `A` on `subject` on the session's branch as
    /// [`Session::act`] would run one fresh attempt — admitted, drafted by
    /// `write`, every derived output settled and every law, constraint and
    /// bound rule judged — but never commits it: `inspect` reads the
    /// settled head, with what `write` answered, and then it is dropped.
    /// Nothing reaches the home: no WAL record, no LSN, no branch, no
    /// stored blob; long fields live in memory only while `inspect` runs.
    /// A refusal is the typed one the commit would have met. `inspect`
    /// sees the head as the actor would observe it once committed, through
    /// a [`PreviewSnapshot`] lent for the call alone. What it answers, a
    /// refusal included, is handed over only while the actor's authority
    /// still covers every row and edge it was disclosed, as the settled head
    /// would stand on the home's head now ([`Error::ReleaseUnavailable`]
    /// otherwise).
    ///
    /// Ask nested recipes on the lent job, for example
    /// `seen.with_job(|job| job.ask::<Shipment>(&parcel))`. Here `Shipment`
    /// asks `FreightBand` for a `folded::<Mass>` result and `Stock` for
    /// `reduced::<OnHand>`. Both see the settled draft and contribute to
    /// the same release check. Under a memo field ceiling, declare
    /// `reductions(OnHand)` on `Stock`. The complete example is in the host suite
    /// under `stockroom/costing.rs`.
    #[inline]
    pub fn preview_act<A: WorthAction<Basis = worth_query_decl::Latest>, W, R>(
        &self,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, Error>,
        inspect: impl FnOnce(W, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error>
    where
        P: Declares<Action, A>,
    {
        let target = (self.branch()?, self.inner.actor);
        crate::write::preview(&self.inner.core, target, (subject, proof), write, inspect)
    }

    /// Drafts, settles once, and inspects action `A` as [`Self::preview_act`]
    /// does, keeping the settlement as a [`StagedPreview`] that
    /// [`Self::publish_preview`] commits without re-running it. `run` says
    /// whether that commits anew ([`Run::Fresh`]) or at most once per
    /// idempotency key ([`Run::Keyed`]), the key bound as [`Session::act`]
    /// binds it: a retry at either door answers a commit made at the other.
    ///
    /// A key is decided before anything is drafted. One already committed is
    /// [`PreparedPreview::Answered`] with its original receipt wherever the
    /// head stands now, and `write` never runs. An unused one stays claimed
    /// while the staged preview lives, so any other run of it in this home
    /// meets [`Acted::InFlight`]; a refusal, or dropping the preview, frees
    /// it unused.
    #[inline]
    pub fn prepare_preview<A: WorthAction<Basis = worth_query_decl::Latest>, W, R>(
        &self,
        run: Run,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, Error>,
        inspect: impl FnOnce(&W, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<PreparedPreview<P, W, R>, Error>
    where
        P: Declares<Action, A>,
    {
        let target = (self.branch()?, self.inner.actor);
        crate::write::prepare_preview(
            &self.inner.core,
            target,
            (run, subject, proof),
            write,
            inspect,
        )
    }

    /// Publishes an already-settled [`StagedPreview`] directly without
    /// re-running settlement if `(head, authority, policy)` has not moved,
    /// a keyed run's receipt in the same commit. Returns a typed refusal if
    /// anything moved, leaving the home untouched and the key unused.
    #[inline]
    pub fn publish_preview<W>(&self, staged: StagedPreview<P, W>) -> Result<Acted<W>, Error> {
        crate::write::publish_preview(&self.inner.core, self.inner.actor, staged)
    }
}

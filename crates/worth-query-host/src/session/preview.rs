//! The zero-write preview door: [`Session::preview_act`].

use worth_authz::FreshAuthProof;
use worth_id::EntityId;
use worth_query_decl::{Action, Declares, WorthAction};

use super::Session;
use crate::read::PreviewSnapshot;
use crate::write::{Acted, Draft, StagedPreview};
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
    pub fn preview_act<A: WorthAction, W, R>(
        &self,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, Error>,
        inspect: impl FnOnce(W, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error>
    where
        P: Declares<Action, A>,
    {
        let target = (self.branch()?, self.actor);
        crate::write::preview(&self.core, target, (subject, proof), write, inspect)
    }

    /// Drafts, settles once, and inspects action `A` as [`Self::preview_act`]
    /// does, returning both `inspect`'s answer and a [`StagedPreview`] that
    /// [`Self::publish_preview`] can commit directly without re-running
    /// settlement while `(head, authority, policy)` stands unchanged.
    pub fn prepare_preview<A: WorthAction, W, R>(
        &self,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
        write: impl FnOnce(&mut Draft<'_, P, A>) -> Result<W, Error>,
        inspect: impl FnOnce(&W, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<(R, StagedPreview<P, W>), Error>
    where
        P: Declares<Action, A>,
    {
        let target = (self.branch()?, self.actor);
        crate::write::prepare_preview(&self.core, target, (subject, proof), write, inspect)
    }

    /// Publishes an already-settled [`StagedPreview`] directly without
    /// re-running settlement if `(head, authority, policy)` has not moved.
    /// Returns a typed refusal if anything moved, leaving the home untouched.
    pub fn publish_preview<W>(&self, staged: StagedPreview<P, W>) -> Result<Acted<W>, Error> {
        crate::write::publish_preview(&self.core, self.actor, staged)
    }
}

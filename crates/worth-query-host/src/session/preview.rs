//! The zero-write preview door: [`Session::preview_act`].

use worth_authz::FreshAuthProof;
use worth_id::EntityId;
use worth_query_decl::{Action, Declares, WorthAction};

use super::Session;
use crate::read::PreviewSnapshot;
use crate::write::Draft;
use crate::Error;

impl<P> Session<P> {
    /// Runs declared action `A` on `subject` on the session's branch as
    /// [`Session::act`] would run one fresh attempt — admitted, drafted by
    /// `write`, every derived output settled and every law, constraint and
    /// bound rule judged — but never commits it: `inspect` reads the
    /// settled head, with what `write` answered, and then it is dropped.
    /// Nothing reaches the home: no WAL record, no LSN, no branch, no
    /// stored blob; derived blobs live in memory only while `inspect` runs.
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
}

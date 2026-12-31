//! Durable reads use one selection and the same head fence as publication.

use worth_id::BranchId;
use worth_relational::BranchHead;

use super::{Session, SessionBranches};
use crate::home::Fenced;
use crate::{Error, ReviewedHead, Shown};

impl<P> SessionBranches<'_, P> {
    /// Whether `branch` is memory-only or a gesture. Requires entry as the
    /// session's reader, except for a gesture the session stands on: it
    /// learned that class by entering, and it answers alike until it
    /// switches away, whether the gesture is open, discarded or closed to it.
    pub fn is_speculative(&self, branch: BranchId) -> Result<bool, Error> {
        let (selected, on_gesture) = self.session.inner.selected()?;
        let entered = on_gesture && selected == branch;
        Ok(self.session.inner.durable_view(branch, entered)?.is_none())
    }
}

impl<P> Session<P> {
    /// Whether this session stands on a speculative branch. For a read or
    /// action, acquire the durable head directly instead of checking first.
    #[inline]
    pub fn is_speculative(&self) -> Result<bool, Error> {
        self.inner.is_speculative()
    }

    /// The selected durable position for history and conditional deletion.
    #[inline]
    pub fn durable_branch_head(&self) -> Result<BranchHead, Error> {
        self.inner.durable_head().map(|(head, _)| head)
    }

    /// Authenticate a saved [`Shown::review_token`] for the current durable
    /// branch and reader. A valid token can be stale. [`Self::act_reviewed`]
    /// checks current write authority and answers a retry before checking movement.
    pub fn decode_reviewed_head(&self, bytes: &[u8]) -> Result<ReviewedHead, Error> {
        ReviewedHead::decode(
            bytes,
            self.inner.core.cursor_key(),
            self.reader(),
            self.durable_branch_head()?,
        )
    }

    /// A single review of the selected durable branch. Like a display offer,
    /// its pin and write basis come from one authorized view. Refuses
    /// memory-only branches and gestures with [`Error::SpeculativeBranch`].
    #[inline]
    pub fn durable_shown(&self) -> Result<Shown<P>, Error> {
        let (head, view) = self.inner.durable_head()?;
        let core = &self.inner.core;
        Ok(Shown::from_view(
            core,
            self.reader(),
            head,
            view,
            core.now()?,
        ))
    }
}

impl crate::session::SessionCore {
    fn is_speculative(&self) -> Result<bool, Error> {
        let (branch, on_gesture) = self.selected()?;
        Ok(self.durable_view(branch, on_gesture)?.is_none())
    }

    fn durable_head(&self) -> Result<(BranchHead, Fenced), Error> {
        let (branch, on_gesture) = self.selected()?;
        self.durable_view(branch, on_gesture)?
            .ok_or(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::SpeculativeBranch { branch },
            ))
    }

    /// The branch the session stands on and whether it entered it as a
    /// gesture, read together: a switch between the two would lose what
    /// the session knows of a cancelled gesture. Never held over a read.
    fn selected(&self) -> Result<(BranchId, bool), Error> {
        let standing = self.standing.lock()?;
        Ok((standing.branch(), standing.on_gesture()))
    }

    /// The token and view of `branch`'s head from one root, or `None` when
    /// it is speculative. A gesture never becomes durable, so one this
    /// session stood on (`entered_gesture`) is refused before its grants or
    /// existence are read: the answer never tells a revocation from a
    /// cancellation.
    fn durable_view(
        &self,
        branch: BranchId,
        entered_gesture: bool,
    ) -> Result<Option<(BranchHead, Fenced)>, Error> {
        self.core.require_open()?;
        if entered_gesture {
            return Ok(None);
        }
        let view = self.core.open_view(branch, self.reader(), None)?;
        let (token, speculative) = self
            .core
            .release_through(&view.view, || view.view.branch_head())?;
        Ok((!speculative).then_some((token, view)))
    }
}

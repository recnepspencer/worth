//! Durable reads use one selection and the same head fence as publication.

use worth_id::BranchId;
use worth_relational::ExpectedHeadToken;

use super::{Session, SessionBranches};
use crate::home::Fenced;
use crate::read::PinnedSnapshot;
use crate::Error;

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

    /// A conditional action token for the selected durable head. A switch
    /// to a different branch, even at the same commit, cannot satisfy
    /// [`Self::act_expected`] with this token.
    #[inline]
    pub fn durable_expected_head(&self) -> Result<ExpectedHeadToken, Error> {
        self.inner.durable_expected_head()
    }

    /// Pin the exact head named by the returned token. Use the snapshot
    /// for review and the token for [`Self::act_expected`]. Both this and
    /// [`Self::durable_expected_head`] refuse a memory-only fork or gesture
    /// with [`Error::SpeculativeBranch`]. Ordinary [`Self::pin`] allows previews.
    #[inline]
    pub fn durable_head_pin(&self) -> Result<(ExpectedHeadToken, PinnedSnapshot<P>), Error> {
        let (token, view) = self.inner.durable_head()?;
        Ok((
            token,
            PinnedSnapshot::from_view(&self.inner.core, view, self.reader()),
        ))
    }
}

impl crate::session::SessionCore {
    fn is_speculative(&self) -> Result<bool, Error> {
        let (branch, on_gesture) = self.selected()?;
        Ok(self.durable_view(branch, on_gesture)?.is_none())
    }

    fn durable_expected_head(&self) -> Result<ExpectedHeadToken, Error> {
        self.durable_head().map(|(token, _)| token)
    }

    fn durable_head(&self) -> Result<(ExpectedHeadToken, Fenced), Error> {
        let (branch, on_gesture) = self.selected()?;
        self.durable_view(branch, on_gesture)?
            .ok_or(Error::SpeculativeBranch { branch })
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
    ) -> Result<Option<(ExpectedHeadToken, Fenced)>, Error> {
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

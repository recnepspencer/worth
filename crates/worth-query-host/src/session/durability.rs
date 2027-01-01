//! Durable reads use one selection and the same head fence as publication.

use worth_id::BranchId;
use worth_relational::BranchHead;

use super::{Session, SessionBranches};
use crate::home::Fenced;
use crate::{Error, ReviewedHead, Shown};

impl<P: worth_query_decl::lowering::ProgramScope> SessionBranches<'_, P> {
    pub(crate) fn is_speculative_inner(&self, branch: BranchId) -> Result<bool, Error> {
        let (selected, on_gesture) = self.session.inner.selected()?;
        let entered = on_gesture && selected == branch;
        Ok(self.session.inner.durable_view(branch, entered)?.is_none())
    }
}

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    /// MAC a disclosed representation under this home's key and this audience.
    pub fn representation_signer(
        &self,
    ) -> impl Fn(&[u8], &[u8]) -> [u8; 32] + Send + Sync + use<P> {
        let key = self.inner.core.cursor_key().clone();
        let principal = self.principal();
        let purpose = self.purpose().map(|p| p.get().to_le_bytes());
        move |read, body| {
            let payload = worth_id::derive(
                worth_id::Domain::HttpRepresentation,
                &[
                    &principal.to_le_bytes(),
                    purpose.as_slice().as_flattened(),
                    read,
                    body,
                ],
            );
            key.tag(b"worth.http.representation/v1", &payload)
        }
    }

    /// Fence a conditional write at the durable position sampled for its query guard.
    pub fn review_position(&self) -> Result<ReviewedHead, Error> {
        Ok(*self.durable_shown_inner()?.head())
    }

    #[inline]
    pub(crate) fn is_speculative_inner(&self) -> Result<bool, Error> {
        self.inner.is_speculative()
    }

    #[inline]
    pub(crate) fn durable_branch_head_inner(&self) -> Result<BranchHead, Error> {
        self.inner.durable_head().map(|(head, _)| head)
    }

    pub(crate) fn decode_reviewed_head_inner(&self, bytes: &[u8]) -> Result<ReviewedHead, Error> {
        ReviewedHead::decode(
            bytes,
            self.inner.core.cursor_key(),
            self.reader(),
            self.durable_branch_head_inner()?,
        )
    }

    #[inline]
    pub(crate) fn durable_shown_inner(&self) -> Result<Shown<P>, Error> {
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

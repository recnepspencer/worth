//! Push the disclosed publications in a fixed audience's live window.
use super::Changes;
use crate::{CommitNotice, Error, Session};

/// Keeps a branch listener registered. Drop it to stop listening.
#[must_use = "dropping the watch unsubscribes it"]
pub struct CommitWatch {
    _changes: Changes,
}

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    /// Listen on this branch as this reader, even after a session switch.
    /// Each notice identifies the head at publication, including a visible
    /// child insertion, deletion or relation move that preserves access.
    /// Hidden-only edits leave pending notices intact and emit none.
    /// Entry loss, authority resets, disclosure failures and overflow
    /// discard pending notices. Keep callbacks short and use a live query
    /// for a resynchronizing view.
    ///
    /// ```
    /// # use worth_query_host::{CommitWatch, Error, Session};
    /// # fn listen<P: worth_query_decl::lowering::ProgramScope>(session: &Session<P>) -> Result<CommitWatch, Error> {
    /// session.on_commit(|notice| {
    ///     println!("{:?} moved to {:?}", notice.branch, notice.head);
    /// })
    /// # }
    /// ```
    #[inline]
    pub fn on_commit(
        &self,
        notify: impl Fn(CommitNotice) + Send + Sync + 'static,
    ) -> Result<CommitWatch, Error> {
        self.inner.on_commit(notify)
    }
}

impl crate::session::SessionCore {
    fn on_commit(
        &self,
        notify: impl Fn(CommitNotice) + Send + Sync + 'static,
    ) -> Result<CommitWatch, Error> {
        let changes = self.changes()?;
        changes.cursor.listen_commits(notify)?;
        Ok(CommitWatch { _changes: changes })
    }
}

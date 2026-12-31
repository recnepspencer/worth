//! What plugin code holds: a session as the plugin's own principal, acting
//! for its manifest's purpose, that reads only what disclosure lets that
//! principal and purpose see and writes only through the program's
//! declared actions. It hands out no home, governance, storage, branch or
//! session handle, so plugin code reaches nothing around those two doors.
use worth_query_decl::lowering::{Action, Declares, WorthAction};
use worth_query_decl::{EntityId, PurposeId};
use worth_query_host::{Draft, PinnedSnapshot, Run, Session};

use crate::Error;

/// A session of one active plugin. See [`PluginHost::open_session`].
///
/// [`PluginHost::open_session`]: crate::PluginHost::open_session
pub struct PluginSession<P> {
    session: Session<P>,
}

impl<P> PluginSession<P> {
    pub(crate) fn new(session: Session<P>) -> Self {
        Self { session }
    }

    pub fn principal(&self) -> EntityId {
        self.session.principal()
    }

    /// The purpose every read and write of the session acts for.
    pub fn purpose(&self) -> Option<PurposeId> {
        self.session.purpose()
    }

    /// A snapshot of `MAIN` as disclosure lets the plugin read it.
    pub fn pin(&self) -> Result<PinnedSnapshot<P>, Error> {
        Ok(self.session.pin()?)
    }

    /// Runs declared action `A` as the plugin, in one commit.
    pub fn act<
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + worth_query_decl::lowering::WorthRow,
        R,
    >(
        &self,
        run: Run<'_, A>,
        write: impl FnMut(&mut Draft<'_, P, A>, &A) -> Result<R, Error>,
    ) -> Result<R, Error>
    where
        P: Declares<Action, A>,
    {
        if run.subject() != self.session.principal() {
            return Err(Error::InvalidConfig);
        }
        let acted = self.session.try_act::<A, R, Error>(run, write)?;
        Ok(acted.executed()?.0)
    }
}

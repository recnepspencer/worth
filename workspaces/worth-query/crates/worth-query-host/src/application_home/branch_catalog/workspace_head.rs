//! Authorization for reading the exact serving head through a session.
use super::decision::operate;
use crate::program::InstallableProgram;
use crate::session::{UndoDenial, WorthQueryHostSession};

pub(crate) fn admit_workspace_head_read<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
) -> Result<(), UndoDenial> {
    operate(session, |operation| operation.admit_reading().map(drop))
        .map_err(crate::session::step_denial::from_branch)
}

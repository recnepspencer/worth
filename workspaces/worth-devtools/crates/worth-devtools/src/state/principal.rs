//! Who the views were captured for. A different principal sees none of them.
use worth_query_host::{InstallableProgram, Session};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct PrincipalKey {
    issuer: String,
    subject: String,
}

impl PrincipalKey {
    pub fn of<P: InstallableProgram>(session: &Session<'_, P>) -> Self {
        let identity = session.principal().identity();
        Self {
            issuer: identity.issuer().to_owned(),
            subject: identity.subject().to_owned(),
        }
    }
}

//! Direct admission follows the latest head. Quarantine publishes only
//! at the revision shown before checking divergence from the fork.

use crate::inbox::WebhookAdmitOutput;
use crate::Error;
use worth_query_decl::lowering::{Action, Declares, Latest, ProgramScope, Reviewed};
use worth_query_host::{Acted, InstalledAction, ReviewedHead, Run, Session};

/// Dispatch the configured admission mode through the installed action's
/// declared basis. A mismatched mode refuses before entering any application
/// code.
// v2-guard: law-trait
pub trait AdmissionBasis<
    P: ProgramScope,
    A: InstalledAction<P, Output = WebhookAdmitOutput, Refusal = Error>,
>
{
    fn direct(_session: &Session<P>, _input: A) -> Result<Acted<WebhookAdmitOutput>, Error>
    where
        P: Declares<Action, A>,
    {
        Err(Error::InvalidConfig)
    }

    fn stage(
        _session: &Session<P>,
        _review: &ReviewedHead,
        _key: [u8; 32],
        _request: [u8; 32],
        _input: A,
    ) -> Result<Acted<WebhookAdmitOutput>, Error>
    where
        P: Declares<Action, A>,
    {
        Err(Error::InvalidConfig)
    }
}

impl<P, A> AdmissionBasis<P, A> for Latest
where
    P: ProgramScope,
    A: InstalledAction<P, Basis = Latest, Output = WebhookAdmitOutput, Refusal = Error>,
{
    fn direct(session: &Session<P>, input: A) -> Result<Acted<WebhookAdmitOutput>, Error>
    where
        P: Declares<Action, A>,
    {
        session.act(Run::fresh(input))
    }
}

impl<P, A> AdmissionBasis<P, A> for Reviewed
where
    P: ProgramScope,
    A: InstalledAction<P, Basis = Reviewed, Output = WebhookAdmitOutput, Refusal = Error>,
{
    fn stage(
        session: &Session<P>,
        review: &ReviewedHead,
        key: [u8; 32],
        request: [u8; 32],
        input: A,
    ) -> Result<Acted<WebhookAdmitOutput>, Error>
    where
        P: Declares<Action, A>,
    {
        let key = worth_query_host::RunKey::unbounded(key).with_request(request);
        session.act(Run::reviewed(review, key, input))
    }
}

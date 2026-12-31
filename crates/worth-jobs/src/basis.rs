//! Direct admission follows the latest head. Quarantine publishes only
//! at the revision shown before checking divergence from the fork.

use crate::Error;
use worth_query_decl::lowering::{Action, Declares, Latest, Reviewed, WorthAction};
use worth_query_host::{Acted, Draft, ReviewedHead, Run, Session};

/// Dispatch the configured admission mode through the action's declared
/// basis. A mismatched mode refuses before entering any application code.
// v2-guard: law-trait
pub trait AdmissionBasis<A: WorthAction> {
    fn direct<P: Declares<Action, A>, R>(
        _session: &Session<P>,
        _write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, Error>,
    ) -> Result<Acted<R>, Error> {
        Err(Error::InvalidConfig)
    }

    fn stage<P: Declares<Action, A>>(
        _session: &Session<P>,
        _review: &ReviewedHead,
        _key: [u8; 32],
        _request: [u8; 32],
        _write: impl FnMut(&mut Draft<'_, P, A>) -> Result<(), Error>,
    ) -> Result<Acted<()>, Error> {
        Err(Error::InvalidConfig)
    }
}

impl<A: WorthAction<Basis = Latest> + worth_query_decl::lowering::WorthRow> AdmissionBasis<A>
    for Latest
{
    fn direct<P: Declares<Action, A>, R>(
        session: &Session<P>,
        mut write: impl FnMut(&mut Draft<'_, P, A>) -> Result<R, Error>,
    ) -> Result<Acted<R>, Error> {
        session.try_act(
            Run::fresh(session.principal(), A::from_slots(&[])?),
            |draft, _| write(draft),
        )
    }
}

impl<A: WorthAction<Basis = Reviewed>> AdmissionBasis<A> for Reviewed {
    fn stage<P: Declares<Action, A>>(
        session: &Session<P>,
        review: &ReviewedHead,
        key: [u8; 32],
        request: [u8; 32],
        write: impl FnMut(&mut Draft<'_, P, A>) -> Result<(), Error>,
    ) -> Result<Acted<()>, Error> {
        let key = worth_query_host::RunKey::unbounded(key).with_request(request);
        session.try_act_reviewed(review, key, session.principal(), None, write)
    }
}

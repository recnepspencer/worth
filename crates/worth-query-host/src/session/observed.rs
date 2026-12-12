//! Session admission and disclosure for volatile reports.
use worth_query_decl::{Declares, ObservedChannelDecl, WorthObservedChannel, WorthProgram};

use super::Session;
use crate::home::{ObservedValue, PrincipalId, ReportStatus};
use crate::lifecycle::FrontDoorOp;
use crate::Error;

impl<P: WorthProgram> Session<P> {
    /// Report only for this session's principal. Admission requires entry
    /// to the branch, independent of whether the reporter can read rows.
    pub fn report<C: WorthObservedChannel>(
        &self,
        sequence: u64,
        value: C,
    ) -> Result<ReportStatus, Error>
    where
        P: Declares<C>,
    {
        self.core.admit(FrontDoorOp::HomeRows)?;
        if sequence == 0 {
            return Err(Error::InvalidReport);
        }
        let bytes = value.encode_report()?;
        let view = self
            .core
            .open_view(self.branch()?, self.reader(), None)?
            .view;
        self.core
            .report(&view, ObservedChannelDecl::of::<C>(), sequence, bytes)
    }

    /// Read only through the subject's disclosed principal row. Denied
    /// readers never look up the slot, even for an absent subject.
    pub fn observed<C: WorthObservedChannel>(
        &self,
        subject: PrincipalId,
    ) -> Result<ObservedValue<C>, Error>
    where
        P: Declares<C>,
    {
        self.core.admit(FrontDoorOp::Read)?;
        self.core
            .observation(self.branch()?, self.reader(), subject, None)
    }
}

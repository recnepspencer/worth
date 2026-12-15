//! Session admission and disclosure for volatile reports.
use worth_query_decl::{
    Declares, Observed, ObservedChannelDecl, WorthObservedChannel, WorthProgram,
};

use super::Session;
use crate::home::{ObservedValue, PrincipalId, ReportStatus};
use crate::lifecycle::FrontDoorOp;
use crate::{Error, ReportConnection, Timestamp};

impl<P: WorthProgram> Session<P> {
    /// Report only for this session's principal. Admission requires entry
    /// to the branch, independent of whether the reporter can read rows.
    /// An enrolled stream owns reporting exclusively until released.
    pub fn report<C: WorthObservedChannel>(
        &self,
        sequence: u64,
        value: C,
    ) -> Result<ReportStatus, Error>
    where
        P: Declares<Observed, C>,
    {
        self.core.admit(FrontDoorOp::HomeRows)?;
        if sequence == 0 {
            return Err(Error::InvalidReport);
        }
        let bytes = value.encode_report()?;
        self.core.report(
            self.branch()?,
            self.reader(),
            ObservedChannelDecl::of::<C>(),
            sequence,
            bytes,
            None,
        )
    }

    /// Read only through the subject's disclosed principal row. Denied
    /// readers never look up the slot, even for an absent subject.
    pub fn observed<C: WorthObservedChannel>(
        &self,
        subject: PrincipalId,
    ) -> Result<ObservedValue<C>, Error>
    where
        P: Declares<Observed, C>,
    {
        self.core.admit(FrontDoorOp::Read)?;
        self.core
            .observation(self.branch()?, self.reader(), subject, None)
    }

    /// Replace this principal's previous stream on this branch and channel.
    /// The signed transport deadline is an upper bound on admission, never
    /// an observation timestamp. A new stream inherits the registration's floor.
    pub fn enroll_reporter<C: WorthObservedChannel>(
        &self,
        until: Timestamp,
    ) -> Result<ReportConnection, Error>
    where
        P: Declares<Observed, C>,
    {
        self.core.admit(FrontDoorOp::HomeRows)?;
        self.core.enroll_reporter(
            self.branch()?,
            self.reader(),
            ObservedChannelDecl::of::<C>(),
            until,
            |bytes| {
                if C::decode_report(bytes)?.encode_report()? != bytes {
                    return Err(Error::InvalidReport);
                }
                Ok(())
            },
        )
    }
}

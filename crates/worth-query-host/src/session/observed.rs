//! Session admission and disclosure for volatile reports.
use worth_query_decl::{
    lowering::ObservedChannelDecl, Declares, Observed, WorthObservedChannel, WorthProgram,
};

use super::Session;
use crate::Error;
use worth_query_decl::EntityId;
use worth_query_runtime::ObservedValue;
use worth_query_runtime::ReportStatus;

impl<P: WorthProgram> Session<P> {
    /// Report only for this session's principal. Admission requires entry
    /// to the branch, independent of whether the reporter can read rows.
    /// An enrolled stream owns reporting exclusively until released.
    #[inline]
    pub fn report<C: WorthObservedChannel>(
        &self,
        sequence: u64,
        value: C,
    ) -> Result<ReportStatus, Error>
    where
        P: Declares<Observed, C>,
    {
        let bytes = self.inner.encode_report(sequence, &value)?;
        self.inner.core.report(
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
    #[inline]
    pub fn observed<C: WorthObservedChannel>(
        &self,
        subject: EntityId,
    ) -> Result<ObservedValue<C>, Error>
    where
        P: Declares<Observed, C>,
    {
        self.inner.core.require_open()?;
        self.inner
            .core
            .observation(self.branch()?, self.reader(), subject, None)
    }
}

impl super::SessionCore {
    fn encode_report<C: WorthObservedChannel>(
        &self,
        sequence: u64,
        value: &C,
    ) -> Result<Vec<u8>, Error> {
        self.core.require_open()?;
        if sequence == 0 {
            return Err(Error::invalid_report());
        }
        Ok(value.encode_report()?)
    }
}

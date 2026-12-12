use super::Store;
use crate::wal::{decode_segment_header, strict_frame};
use crate::wal::{WalLoan, SEGMENT_HEADER_BYTES};
use crate::{Error, RecoveredRecord};
use worth_id::usize_to_u64;

pub struct DurableRange<'a> {
    store: &'a Store,
    loan: WalLoan<'a>,
}

impl Store {
    pub fn read_durable_range(&self, after: u64, through: u64) -> Result<DurableRange<'_>, Error> {
        // Do not slip between retirement planning and unlink.
        let _guard = self
            .checkpoints
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(DurableRange {
            store: self,
            loan: self.wal.loan(after, through)?,
        })
    }
}
impl DurableRange<'_> {
    pub fn records(&self) -> Result<Vec<RecoveredRecord>, Error> {
        self.frames(1)
            .map(|frame| frame.map(|(_, record)| record))
            .collect()
    }

    pub(crate) fn frames(
        &self,
        mut epoch: u32,
    ) -> impl Iterator<Item = Result<(Vec<u8>, RecoveredRecord), Error>> + '_ {
        let mut segments = self.loan.segments.iter().peekable();
        let mut offset = self.loan.starts_at;
        let mut current = None;
        (self.loan.first..)
            .zip(&self.loan.ends)
            .map(move |(expected, &end)| {
                if let Some(segment) = segments.next_if(|seg| seg.first_lsn <= expected) {
                    let name = segment.name();
                    let header = self
                        .store
                        .media
                        .read_range(&name, 0, SEGMENT_HEADER_BYTES)?;
                    if decode_segment_header(&name, &header, self.store.home)? != segment.first_lsn
                        || !header.ends_with(&[0; 4])
                    {
                        return Err(Error::ArchiveDiverged);
                    }
                    if expected == segment.first_lsn {
                        offset = usize_to_u64(SEGMENT_HEADER_BYTES);
                    }
                    current = Some(name);
                }
                let name = current.as_ref().ok_or(Error::ArchiveDiverged)?;
                let len = usize::try_from(end.checked_sub(offset).ok_or(Error::ArchiveDiverged)?)
                    .map_err(|_| Error::Exhausted)?;
                let bytes = self.store.media.read_range(name, offset, len)?;
                let record: RecoveredRecord =
                    strict_frame(&bytes, expected, epoch, self.store.epoch.get())?.into();
                epoch = record.stamp().epoch().get();
                offset = end;
                Ok((bytes, record))
            })
    }
}

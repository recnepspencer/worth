//! Walk a bounded series of neighboring originals under one protected reader.
use std::ops::RangeInclusive;

use sha2::{Digest, Sha256};
use worth_store_physical_format::{PersistedRecordIdentity, RootRoutingCoordinateKey};

use super::lookup::{entry, persisted};
use super::{OrderedJournal, OrderedJournalReadFailure as Failure};
use crate::physical_runtime::{
    PhysicalRecordId, PhysicalRecordReader, RecordByteLimit, RecordReadLimits, RecordReadSession,
};
use worth_store_ordered_journal::facade::{JournalRecordHeader, MAXIMUM_HEADER_BYTES};

impl OrderedJournal<'_> {
    /// Read one consecutive window newest first. Each predecessor comes from
    /// the previous header's immediate link. Every callback sees a verified
    /// complete payload in the supplied scratch.
    pub(in crate::physical_runtime) fn visit_payload_window(
        &self,
        positions: RangeInclusive<u64>,
        scratch: &mut [u8],
        routing_scratch: &mut Vec<RootRoutingCoordinateKey>,
        mut visit: impl FnMut(PersistedRecordIdentity, &[u8]) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let reader = self.reader()?;
        let newest = self.locate_header(&reader, *positions.end(), None)?;
        let mut record = persisted(newest.record());
        for position in positions.rev() {
            let limit =
                RecordReadLimits::new(RecordByteLimit::new(u32::MAX).expect("nonzero limit"));
            let mut session = reader
                .open_journal_window_record(
                    PhysicalRecordId::from_persisted(record),
                    limit,
                    routing_scratch,
                )
                .map_err(Failure::Open)?;
            let mut prefix = [0; MAXIMUM_HEADER_BYTES];
            let mut filled = 0;
            while filled < prefix.len() {
                let read = session
                    .read_next(&mut prefix[filled..])
                    .map_err(Failure::Stream)?;
                if read == 0 {
                    break;
                }
                filled += read;
            }
            let header = JournalRecordHeader::decode(
                &prefix[..filled],
                self.name,
                record,
                Some(session.observation().bytes_requested()),
            )
            .map_err(|_| Failure::Damaged)?;
            if header.position != position {
                return Err(Failure::Damaged);
            }
            let previous = header.spine.first().copied();
            let payload =
                self.finish_payload(&reader, record, header, session, &prefix[..filled], scratch)?;
            visit(record, payload)?;
            if let Some(previous) = previous {
                if previous.position.checked_add(1) != Some(position) {
                    return Err(Failure::Damaged);
                }
                record = previous.persisted().ok_or(Failure::Damaged)?;
            } else if position != 1 {
                return Err(Failure::Damaged);
            }
        }
        Ok(())
    }

    fn finish_payload<'a>(
        &self,
        reader: &PhysicalRecordReader,
        record: PersistedRecordIdentity,
        header: JournalRecordHeader,
        mut session: RecordReadSession,
        prefix: &[u8],
        scratch: &'a mut [u8],
    ) -> Result<&'a [u8], Failure> {
        let limit = scratch.len() as u64;
        let payload = usize::try_from(header.payload_bytes)
            .ok()
            .and_then(|len| scratch.get_mut(..len))
            .ok_or(Failure::LimitExceeded {
                payload_bytes: header.payload_bytes,
            })?;
        if header.chunk_count != 0 {
            drop(session);
            let mut stream =
                self.open_resolved_payload(reader, None, entry(record, &header), header, limit)?;
            let mut filled = 0;
            while filled < payload.len() {
                let read = stream.read_next(&mut payload[filled..])?;
                if read == 0 {
                    return Err(Failure::Damaged);
                }
                filled += read;
            }
            return if stream.read_next(&mut [0])? == 0 {
                Ok(payload)
            } else {
                Err(Failure::Damaged)
            };
        }
        let (wire_header, buffered_payload) = prefix.split_at(header.encoded_bytes());
        let mut filled = buffered_payload.len();
        payload
            .get_mut(..filled)
            .ok_or(Failure::Damaged)?
            .copy_from_slice(buffered_payload);
        while filled < payload.len() {
            let read = session
                .read_next(&mut payload[filled..])
                .map_err(Failure::Stream)?;
            if read == 0 {
                return Err(Failure::Damaged);
            }
            filled += read;
        }
        if session.read_next(&mut [0]).map_err(Failure::Stream)? != 0
            || <[u8; 32]>::from(Sha256::digest(&*payload)) != *header.payload_sha256.bytes()
        {
            return Err(Failure::Damaged);
        }
        if let Some(head) = self
            .head_anchor(reader)
            .filter(|head| head.generation() == header.position)
        {
            let mut digest = Sha256::new_with_prefix(wire_header);
            digest.update(&*payload);
            if <[u8; 32]>::from(digest.finalize()) != head.record_payload_sha256() {
                return Err(Failure::Damaged);
            }
        }
        Ok(payload)
    }
}

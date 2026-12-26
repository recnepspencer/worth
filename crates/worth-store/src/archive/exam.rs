//! WRTEXAM1. All object names are derived locally. Stage in private
//! scratch and reuse the archive reader, including stock frame and blob
//! admission.
use super::format::{check, size};
use super::range::{self, Interval};
use super::{
    bad, hex, name, AnchorRequest, AuditInterval, BackupArchive, BackupReceipt, Header, Pack,
    RecoveryLimits, Scratch, SignedAnchor, VerifiedChain, HEADER,
};
use crate::little_endian::LeReader;
use crate::{BackupId, Error, MediaOp};
use std::io::Read;
use worth_id::usize_to_u64;

type Sink<'a> = dyn FnMut(&[u8]) -> std::io::Result<()> + 'a;

const MAGIC: &[u8] = b"WRTEXAM1\x01\0\0\0";
const BASE: u8 = 1;
const ANCHOR: u8 = 2;
const RANGE: u8 = 3;
const PART: u8 = 4;

struct Output<'a> {
    dst: &'a mut Pack<'a>,
    left: u64,
}

impl Output<'_> {
    fn send(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let n = usize_to_u64(bytes.len());
        check(n, self.left)?;
        self.left -= n;
        (self.dst)(bytes)
    }
    fn object(&mut self, tag: u8, bytes: &[u8]) -> Result<(), Error> {
        self.send(&[tag])?;
        self.send(&usize_to_u64(bytes.len()).to_le_bytes())?;
        self.send(bytes)
    }
}

fn inventory(
    ns: &str,
    parts: u64,
    mut transfer: impl FnMut(&str, u64) -> Result<Vec<u8>, Error>,
) -> Result<(), Error> {
    let bytes = transfer(
        &format!("{ns}-inventory"),
        parts.checked_mul(41).ok_or(Error::Exhausted)?,
    )?;
    let mut input = LeReader::new("inventory", &bytes);
    for _ in 0..parts {
        let path = name(ns, input.u8()?, input.array()?);
        transfer(&path, input.u64()?)?;
    }
    input.end()
}

impl BackupArchive {
    pub(crate) fn pack_base(
        &self,
        receipt: BackupReceipt,
        out: &mut Pack<'_>,
        limits: RecoveryLimits,
    ) -> Result<u64, Error> {
        let open = receipt
            .source
            .filter(|_| receipt.issued == Some((receipt.id, receipt.cut)))
            .ok_or(Error::ReplicaRole)?;
        check(receipt.parts, limits.max_parts)?;
        self.pack_inventory(
            &hex(&receipt.id.attempt),
            receipt.parts,
            Some(receipt.id),
            out,
            limits,
        )?;
        Ok(open)
    }

    pub(super) fn pack_inventory(
        &self,
        ns: &str,
        count: u64,
        base: Option<BackupId>,
        out: &mut Pack<'_>,
        limits: RecoveryLimits,
    ) -> Result<(), Error> {
        let mut output = Output {
            dst: out,
            left: limits.max_bytes,
        };
        if let Some(id) = base {
            self.send_base(id, &mut output)?;
        }
        self.send_inventory(ns, count, &mut output)
    }

    /// Reads a packed base from `src` to its end, streaming verified chunks into `target` if supplied.
    pub(crate) fn unpack_base_into(
        src: &mut dyn Read,
        limits: RecoveryLimits,
        scratch: Scratch<'_>,
        target: Option<&crate::BlobStore>,
    ) -> Result<VerifiedChain, Error> {
        let archive = Self::scratch_in(scratch)?;
        let mut input = Input {
            src: &mut *src,
            left: limits.max_bytes,
            objects: 1,
            tag: None,
        };
        let base = input.base(&archive)?;
        archive.unpack_inventory(&hex(&base.id.attempt), base.parts, src, limits)?;
        archive.verify_base_into(base.id, limits, target, scratch)
    }

    pub(super) fn unpack_inventory(
        &self,
        ns: &str,
        count: u64,
        src: &mut dyn Read,
        limits: RecoveryLimits,
    ) -> Result<(), Error> {
        check(count, limits.max_parts)?;
        let mut input = Input {
            src: &mut *src,
            left: limits.max_bytes,
            objects: count + 1,
            tag: None,
        };
        input.receive_inventory(self, ns, count)?;
        if !matches!(src.read(&mut [0]), Ok(0)) {
            return Err(bad("trailing inventory objects"));
        }
        Ok(())
    }

    fn send_inventory(&self, ns: &str, count: u64, out: &mut Output<'_>) -> Result<(), Error> {
        inventory(ns, count, |path, len| {
            check(len, out.left)?;
            let bytes = self.read(path, size(len)?)?;
            out.object(PART, &bytes)?;
            Ok(bytes)
        })
    }

    /// Emit bounded chunks of a canonical package. Host owns the writer
    /// and custody. This method cannot authenticate external endorsements.
    pub fn export_audit(
        &self,
        chain: &VerifiedChain,
        interval: AuditInterval,
        out: &mut Sink<'_>,
    ) -> Result<AnchorRequest, Error> {
        let limits = chain.limits;
        check(usize_to_u64(interval.anchors.len()), limits.max_parts)?;
        check(usize_to_u64(interval.rollovers.len()), limits.max_parts)?;
        let bases = interval
            .rollovers
            .iter()
            .map(|&id| Ok(self.verify(id, limits)?.receipt()))
            .collect::<Result<Vec<_>, Error>>()?;
        let tip = chain.compare(&interval.anchors, &bases)?;
        let ranges = chain
            .intervals
            .partition_point(|(_, r)| r.through <= tip.end_lsn());
        let selected = chain
            .intervals
            .get(..ranges)
            .ok_or(Error::OutsideCoverage)?;
        let base = chain.base().receipt();
        let mut count = base
            .parts
            .checked_add(2) // enrollment descriptor and inventory
            .and_then(|n| n.checked_add(usize_to_u64(interval.anchors.len())))
            .and_then(|n| n.checked_add(usize_to_u64(bases.len())))
            .ok_or(Error::Exhausted)?;
        for (_, range) in selected {
            count = count
                .checked_add(range.parts)
                .and_then(|n| n.checked_add(3))
                .ok_or(Error::Exhausted)?;
        }
        check(count, limits.max_parts)?;
        let mut write =
            |bytes: &[u8]| out(bytes).map_err(|e| Error::io(MediaOp::Write, "audit", &e));
        let mut output = Output {
            dst: &mut write,
            left: limits.max_bytes,
        };
        output.send(MAGIC)?;
        output.send(&count.to_le_bytes())?;
        self.send_base(base.id, &mut output)?;
        for anchor in &interval.anchors {
            output.object(ANCHOR, &anchor.encode()?)?;
        }
        for later in bases {
            self.send_base(later.id, &mut output)?;
        }
        for (prev, range) in selected {
            let mut bytes = range.encode(base, *prev);
            bytes.extend_from_slice(&range.digest);
            output.object(RANGE, &bytes)?;
        }
        self.send_inventory(&hex(&base.id.attempt), base.parts, &mut output)?;
        for (prev, range) in selected {
            let ns = format!("r-{}", hex(&range::namespace(*prev, range.through)));
            check(range.frame_bytes, output.left)?;
            output.object(
                PART,
                &self.read(&format!("{ns}-frames"), size(range.frame_bytes)?)?,
            )?;
            self.send_inventory(&ns, range.parts, &mut output)?;
        }
        Ok(tip.clone())
    }

    fn send_base(&self, id: BackupId, output: &mut Output<'_>) -> Result<(), Error> {
        let bytes = self.descriptor(id.attempt)?;
        if BackupId::bind(id.attempt, &bytes) != id {
            return Err(Error::ArchiveDiverged);
        }
        let mut body = id.attempt.to_vec();
        body.extend_from_slice(&bytes);
        output.object(BASE, &body)
    }
}

struct Input<'a> {
    src: &'a mut dyn Read,
    left: u64,
    objects: u64,
    tag: Option<u8>,
}

impl Input<'_> {
    fn read<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        check(usize_to_u64(N), self.left)?;
        self.left -= usize_to_u64(N);
        let mut buf = [0; N];
        self.src
            .read_exact(&mut buf)
            .map_err(|_| bad("short audit stream"))?;
        Ok(buf)
    }
    fn peek(&mut self) -> Result<Option<u8>, Error> {
        if self.objects > 0 && self.tag.is_none() {
            let [tag] = self.read()?;
            self.tag = Some(tag);
        }
        Ok(self.tag)
    }
    fn object(&mut self, tag: u8, exact: Option<u64>) -> Result<Vec<u8>, Error> {
        if self.peek()? != Some(tag) {
            return Err(bad("audit object order"));
        }
        self.tag = None;
        self.objects -= 1;
        let length = u64::from_le_bytes(self.read()?);
        if exact.is_some_and(|n| n != length) || (tag == ANCHOR && length > 485) {
            return Err(bad("audit object length"));
        }
        check(length, self.left)?;
        self.left -= length;
        // Even a caller with a very high cap need not allocate the advertised
        // length until those bytes actually arrive.
        let mut buf = Vec::new();
        (&mut *self.src)
            .take(length)
            .read_to_end(&mut buf)
            .map_err(|_| bad("audit read"))?;
        if usize_to_u64(buf.len()) != length {
            return Err(bad("short audit object"));
        }
        Ok(buf)
    }
    fn receive_inventory(
        &mut self,
        archive: &BackupArchive,
        ns: &str,
        count: u64,
    ) -> Result<(), Error> {
        inventory(ns, count, |path, len| {
            let bytes = self.object(PART, Some(len))?;
            archive.write(path, &bytes)?;
            Ok(bytes)
        })
    }
    fn base(&mut self, archive: &BackupArchive) -> Result<BackupReceipt, Error> {
        let bytes = self.object(BASE, Some(usize_to_u64(HEADER + 32)))?;
        let (attempt, body) = bytes
            .split_first_chunk::<32>()
            .ok_or(Error::ArchiveDiverged)?;
        let header = Header::decode(body)?;
        archive.write(&format!("{}-base", hex(attempt)), body)?;
        Ok(header.receipt(BackupId::bind(*attempt, body)))
    }
}

fn invalid_range(after: u64) -> Error {
    Error::corrupt("audit range", after, "invalid range after exclusive LSN")
}

/// Structurally admitted media. No signature or custody claim.
pub struct AuditPackage {
    anchors: Vec<SignedAnchor>,
    rollovers: Vec<BackupReceipt>,
    chain: VerifiedChain,
}

impl AuditPackage {
    pub fn read(src: &mut dyn Read, limits: RecoveryLimits) -> Result<Self, Error> {
        let mut input = Input {
            src,
            left: limits.max_bytes,
            objects: 0,
            tag: None,
        };
        if input.read::<12>()? != MAGIC {
            return Err(bad("audit header"));
        }
        input.objects = u64::from_le_bytes(input.read()?);
        check(input.objects, limits.max_parts)?;
        let archive = BackupArchive::scratch()?;
        let base = input.base(&archive)?;
        let mut anchors = Vec::new();
        while input.peek()? == Some(ANCHOR) {
            anchors.push(SignedAnchor::decode(&input.object(ANCHOR, None)?)?);
        }
        if anchors.is_empty() {
            return Err(bad("unsigned audit"));
        }
        let mut rollovers = Vec::new();
        while input.peek()? == Some(BASE) {
            rollovers.push(input.base(&archive)?);
        }
        // Archive ID only namespaces local files. No path or index travels.
        let mut prev = base.initial([0; 32]);
        let mut parts = Vec::new();
        while input.peek()? == Some(RANGE) {
            let bytes = input.object(RANGE, Some(usize_to_u64(range::HEADER)))?;
            let range =
                Interval::decode(&bytes, base, prev).map_err(|_| invalid_range(prev.through))?;
            check(range.through - base.cut.through, limits.max_entries)?;
            archive.write(
                &range::path(range::key(prev)),
                &range::stored(bytes, prev.range),
            )?;
            parts.push((
                prev.through,
                format!("r-{}", hex(&range::namespace(prev, range.through))),
                range.frame_bytes,
                range.parts,
            ));
            prev = range.receipt(prev);
        }
        input.receive_inventory(&archive, &hex(&base.id.attempt), base.parts)?;
        for (after, ns, frames, count) in parts {
            let bytes = input
                .object(PART, Some(frames))
                .map_err(|_| invalid_range(after))?;
            archive
                .write(&format!("{ns}-frames"), &bytes)
                .map_err(|_| invalid_range(after))?;
            input
                .receive_inventory(&archive, &ns, count)
                .map_err(|_| invalid_range(after))?;
        }
        if input.objects != 0 || !matches!(input.src.read(&mut [0]), Ok(0)) {
            return Err(bad("trailing audit data"));
        }
        let mut after = None;
        let mut chain = archive.start_chain(prev.base, Some(prev.archive), limits, Scratch::Ram)?;
        archive
            .check_chain(prev, &mut chain, &mut after)
            .map_err(|error| after.map_or(error, invalid_range))?;
        Ok(Self {
            anchors,
            rollovers,
            chain,
        })
    }

    pub fn anchors(&self) -> &[SignedAnchor] {
        &self.anchors
    }

    /// Compare every anchor byte with the admitted history. The caller
    /// must authenticate the signatures and expected interval separately.
    pub fn into_chain(self) -> Result<VerifiedChain, Error> {
        let tip = self.chain.compare(&self.anchors, &self.rollovers)?;
        let end =
            self.chain.base().receipt().cut.through + usize_to_u64(self.chain.records().len());
        if tip.end_lsn() != end {
            return Err(Error::ArchiveDiverged);
        }
        Ok(self.chain)
    }
}

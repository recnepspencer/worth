//! A sealed packet read back where it was carried, and judged against the draft
//! the receiving Home makes.
use super::archive_authoring::WorthQueryImportedRecords;
use super::outcome::WorthQueryMergePreview;
use super::resolution_choice::WorthQueryRecordedResolution;
use super::review_packet::{encoded_packet, PACKET_DOMAIN, WORTH_QUERY_REVIEW_PACKET_VERSION};
use worth_runtime_world::facade::CompositeCommitIdentity;

/// The heads and choices of a carried packet. Its changes are never read: the
/// receiving Home drafts its own, and admits the packet only as their encoding.
#[derive(Clone, Debug)]
pub struct WorthQueryTransportedReview<'a> {
    packet: &'a [u8],
    heads: [u64; 5],
    bases: Vec<u64>,
    resolved: Vec<(u32, WorthQueryRecordedResolution)>,
}

impl<'a> WorthQueryTransportedReview<'a> {
    /// `None` where the bytes are no packet of this version.
    pub fn decode(packet: &'a [u8]) -> Option<Self> {
        let mut input = Input(packet);
        if input.bytes()? != PACKET_DOMAIN
            || input.bytes()? != WORTH_QUERY_REVIEW_PACKET_VERSION.to_le_bytes()
        {
            return None;
        }
        let mut heads = [0; 5];
        for head in &mut heads {
            *head = input.u64()?;
        }
        // Archives carry authored changes. A local candidate cannot be admitted
        // by another Home from a transported commit coordinate.
        if input.take(1)? != [0] {
            return None;
        }
        let bases = (0..input.count(8)?)
            .map(|_| input.u64())
            .collect::<Option<_>>()?;
        for _ in 0..input.count(8)? {
            input.bytes()?;
        }
        let resolved = (0..input.count(17)?)
            .map(|_| {
                let index = u32::try_from(input.u64()?).ok()?;
                let choice = WorthQueryRecordedResolution::read(input.bytes()?)?;
                Some((index, choice))
            })
            .collect::<Option<_>>()?;
        (input.0 == [0]).then_some(Self {
            packet,
            heads,
            bases,
            resolved,
        })
    }

    pub const fn target_branch(&self) -> u64 {
        self.heads[0]
    }

    pub const fn target_revision(&self) -> u64 {
        self.heads[1]
    }

    pub const fn target_head(&self) -> u64 {
        self.heads[2]
    }

    pub const fn source_head(&self) -> u64 {
        self.heads[4]
    }

    /// The side chosen for each conflict of the unresolved draft, by its index.
    pub fn resolved(&self) -> &[(u32, WorthQueryRecordedResolution)] {
        &self.resolved
    }

    /// Whether the packet is exactly what its Home would have sealed of the
    /// draft made here, with each record named as that Home names it.
    pub fn seals(
        &self,
        preview: &WorthQueryMergePreview,
        imported: &WorthQueryImportedRecords,
    ) -> bool {
        let mut bases: Vec<_> = preview
            .bases()
            .iter()
            .map(CompositeCommitIdentity::ordinal)
            .collect();
        bases.sort_unstable();
        let changes = (preview.changes(), Some(imported));
        !preview.scope_filtered()
            && preview.conflicts().is_empty()
            && bases == self.bases
            && encoded_packet((self.heads, None), &bases, changes, &self.resolved) == self.packet
    }
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let length = usize::try_from(self.u64()?).ok()?;
        self.take(length)
    }

    /// A count of items no shorter than `item` bytes each, so it never exceeds
    /// what the packet holds.
    fn count(&mut self, item: usize) -> Option<usize> {
        let count = usize::try_from(self.u64()?).ok()?;
        (count <= self.0.len() / item).then_some(count)
    }
}

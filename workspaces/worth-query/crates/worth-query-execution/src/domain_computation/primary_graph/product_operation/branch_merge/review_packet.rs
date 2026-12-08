//! What an approver reviews: the canonical content of one sealed merge draft.
//!
//! The digest is SHA-256 over a versioned binary encoding of every field, in
//! canonical order. Two runs that seal the same draft give the same bytes, and
//! no part of it is formatted for display.
use std::borrow::Cow;

use worth_foundational::facade::{prepare_aspect_value_identity_basis, AspectValue};
use worth_foundational::Sha256Digest;
use worth_runtime_world::facade::CompositeCommitIdentity;

use super::archive_authoring::WorthQueryImportedRecords;
use super::change::WorthQuerySemanticChange;
use super::conflict::{WorthQueryMergedColumn, WorthQueryMergedEntity};
use super::outcome::WorthQueryMergePreview;
use super::resolution_choice::WorthQueryRecordedResolution;

mod change;

/// The packet's encoding version. A packet of another version never equals one
/// of this.
pub const WORTH_QUERY_REVIEW_PACKET_VERSION: u16 = 3;

/// What every packet's bytes begin with.
pub(super) const PACKET_DOMAIN: &[u8] = b"worth.review-packet";

/// The digest of one review packet.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WorthQueryReviewDigest([u8; 32]);

impl WorthQueryReviewDigest {
    pub const fn bytes(&self) -> [u8; 32] {
        self.0
    }

    /// The digest of these bytes. Only one equal to a sealed draft's settles it.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

/// The heads a review merges, as its Home pinned them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryReviewHeads {
    pub target_branch: u64,
    pub target_revision: u64,
    pub target_head: CompositeCommitIdentity,
    pub source_branch: u64,
    pub source_head: CompositeCommitIdentity,
    /// The exact settled candidate, where the Home materialized this review.
    pub review_branch_head: Option<CompositeCommitIdentity>,
}

/// One sealed merge draft, as its approver is shown it.
#[derive(Clone, Debug)]
pub struct WorthQueryReviewPacket {
    heads: WorthQueryReviewHeads,
    bases: Vec<CompositeCommitIdentity>,
    changes: Vec<WorthQuerySemanticChange>,
    resolved: Vec<(u32, WorthQueryRecordedResolution)>,
    digest: WorthQueryReviewDigest,
    canonical_len: usize,
    pub(super) authorization: Option<super::WorthQueryAuthorizationImpact>,
}

impl WorthQueryReviewPacket {
    /// The packet of a draft `preview` holds, with the sides chosen for its
    /// conflicts by their canonical index. A draft shown in part has no packet.
    pub fn seal(
        heads: WorthQueryReviewHeads,
        preview: &WorthQueryMergePreview,
        resolved: impl IntoIterator<Item = (u32, WorthQueryRecordedResolution)>,
    ) -> Option<Self> {
        if preview.scope_filtered() || !preview.conflicts().is_empty() {
            return None;
        }
        let mut bases = preview.bases().to_vec();
        bases.sort_unstable_by_key(CompositeCommitIdentity::ordinal);
        let mut resolved: Vec<_> = resolved.into_iter().collect();
        resolved.sort_unstable_by_key(|(index, _)| *index);
        if (0_u32..)
            .zip(&resolved)
            .any(|(expected, (index, _))| expected != *index)
        {
            return None;
        }
        let mut packet = Self {
            heads,
            bases,
            changes: preview.changes().to_vec(),
            resolved,
            digest: WorthQueryReviewDigest([0; 32]),
            canonical_len: 0,
            authorization: None,
        };
        let canonical = packet.canonical_bytes();
        packet.digest = digest(&canonical);
        packet.canonical_len = canonical.len();
        Some(packet)
    }

    pub const fn schema_version(&self) -> u16 {
        WORTH_QUERY_REVIEW_PACKET_VERSION
    }

    pub const fn heads(&self) -> &WorthQueryReviewHeads {
        &self.heads
    }

    /// Every maximal common ancestor, in canonical order.
    pub fn merge_bases(&self) -> &[CompositeCommitIdentity] {
        &self.bases
    }

    /// What settling the draft changes on the target, resolved fields included.
    pub fn changes(&self) -> &[WorthQuerySemanticChange] {
        &self.changes
    }

    /// The side chosen for each conflict, by its index in the unresolved draft.
    pub fn resolved_conflicts(&self) -> &[(u32, WorthQueryRecordedResolution)] {
        &self.resolved
    }

    /// Packets are of whole products only.
    pub const fn scope_filtered(&self) -> bool {
        false
    }

    /// The canonical bytes bound by the digest, before archive framing.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let Self {
            heads,
            bases,
            changes,
            resolved,
            digest: _,
            canonical_len: _,
            authorization: _,
        } = self;
        canonical_bytes(heads, bases, changes, resolved)
    }

    pub const fn canonical_len(&self) -> usize {
        self.canonical_len
    }

    pub const fn digest(&self) -> WorthQueryReviewDigest {
        self.digest
    }
}

fn digest(canonical: &[u8]) -> WorthQueryReviewDigest {
    let mut hashed = Sha256Digest::default();
    hashed.update(canonical);
    WorthQueryReviewDigest(hashed.finish())
}

fn canonical_bytes(
    heads: &WorthQueryReviewHeads,
    bases: &[CompositeCommitIdentity],
    changes: &[WorthQuerySemanticChange],
    resolved: &[(u32, WorthQueryRecordedResolution)],
) -> Vec<u8> {
    let WorthQueryReviewHeads {
        target_branch,
        target_revision,
        target_head,
        source_branch,
        source_head,
        review_branch_head,
    } = *heads;
    let heads = [
        target_branch,
        target_revision,
        target_head.ordinal(),
        source_branch,
        source_head.ordinal(),
    ];
    let bases: Vec<_> = bases.iter().map(CompositeCommitIdentity::ordinal).collect();
    encoded_packet(
        (heads, review_branch_head),
        &bases,
        (changes, None),
        resolved,
    )
}

/// A packet's canonical bytes. Where `imported` is given, records it stands for
/// are named as the Home that archived them names them.
pub(super) fn encoded_packet(
    (heads, candidate): ([u64; 5], Option<CompositeCommitIdentity>),
    bases: &[u64],
    (changes, imported): (
        &[WorthQuerySemanticChange],
        Option<&WorthQueryImportedRecords>,
    ),
    resolved: &[(u32, WorthQueryRecordedResolution)],
) -> Vec<u8> {
    let mut out = Canonical(Vec::new(), imported);
    out.bytes(PACKET_DOMAIN);
    out.bytes(&WORTH_QUERY_REVIEW_PACKET_VERSION.to_le_bytes());
    heads.into_iter().for_each(|head| out.u64(head));
    match candidate {
        None => out.tag(0),
        Some(commit) => {
            out.tag(1);
            let owner = commit.owner_identity();
            match owner.durable() {
                Some(home) => {
                    out.tag(1);
                    out.bytes(&home.home().bytes());
                    out.u64(home.slot().get());
                }
                None => {
                    out.tag(0);
                    out.u64(owner.get());
                }
            }
            out.u64(commit.ordinal());
        }
    }
    out.count(bases.len());
    bases.iter().for_each(|base| out.u64(*base));
    // Each change is encoded alone and the encodings are sorted, so the digest
    // never rests on the order a draft listed them in.
    let mut encoded: Vec<Vec<u8>> = (changes.iter())
        .map(|change| {
            let mut one = Canonical(Vec::new(), imported);
            one.change(change);
            one.0
        })
        .collect();
    encoded.sort_unstable();
    out.count(encoded.len());
    encoded.iter().for_each(|change| out.bytes(change));
    write_resolutions(&mut out, resolved);
    // Packets are of whole products only.
    out.tag(0);
    out.0
}

/// Indexed, length-framed choices do not admit concatenation ambiguity.
fn write_resolutions(out: &mut Canonical<'_>, resolved: &[(u32, WorthQueryRecordedResolution)]) {
    out.count(resolved.len());
    for (index, choice) in resolved {
        out.u64(u64::from(*index));
        out.bytes(choice.bytes());
    }
}

/// Every part's length precedes it, so no two encodings share bytes.
pub(super) struct Canonical<'a>(
    pub(super) Vec<u8>,
    pub(super) Option<&'a WorthQueryImportedRecords>,
);

impl Canonical<'_> {
    pub(super) fn secret(
        &mut self,
        summary: Option<&worth_foundational::facade::SecretFieldSummary>,
    ) {
        self.tag(2);
        self.bytes(&super::secret_projection::comparison_bytes(summary));
    }

    pub(super) fn bytes(&mut self, bytes: &[u8]) {
        self.0
            .extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        self.0.extend_from_slice(bytes);
    }

    pub(super) fn tag(&mut self, tag: u8) {
        self.0.push(tag);
    }

    pub(super) fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub(super) fn count(&mut self, count: usize) {
        self.u64(count as u64);
    }

    pub(super) fn text(&mut self, text: Option<&str>) {
        self.tag(u8::from(text.is_some()));
        self.bytes(text.unwrap_or("").as_bytes());
    }

    pub(super) fn value(&mut self, value: Option<&AspectValue>) {
        self.tag(u8::from(value.is_some()));
        let archived = value.map(|value| match self.1 {
            Some(imported) => imported.archived_value(value),
            None => Cow::Borrowed(value),
        });
        let material = archived.as_deref().map(prepare_aspect_value_identity_basis);
        self.bytes(
            material
                .as_ref()
                .map_or("", |basis| basis.as_str())
                .as_bytes(),
        );
    }

    pub(super) fn entity(&mut self, entity: &WorthQueryMergedEntity) {
        self.text(entity.kind());
        self.value(entity.key());
        self.tag(u8::from(entity.identity().is_some()));
        let identity = entity.identity().map(|held| match self.1 {
            Some(imported) => imported.archived(held),
            None => held,
        });
        let id = identity.map_or((0, 0, 0), |id| {
            (id.partition_id.0, id.local_slot.0, id.generation.0)
        });
        self.u64(u64::from(id.0));
        self.u64(id.1);
        self.u64(u64::from(id.2));
    }

    pub(super) fn column(&mut self, column: &WorthQueryMergedColumn) {
        self.bytes(column.aspect().as_bytes());
        self.bytes(column.field().as_bytes());
    }

    pub(super) fn name_key(&mut self, name: worth_relational::facade::lineage::PersistentNameKey) {
        use worth_relational::facade::lineage::PersistentNameKey as Key;
        self.tag(match name {
            Key::Entity(_) => 0,
            Key::Relation(_) => 1,
            Key::Group(_) => 2,
        });
        self.bytes(name.digest());
    }
}

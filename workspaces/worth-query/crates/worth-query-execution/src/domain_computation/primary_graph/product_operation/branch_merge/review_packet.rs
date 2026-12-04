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
use super::change::{WorthQueryRecordChange, WorthQuerySemanticChange};
use super::conflict::{WorthQueryMergedColumn, WorthQueryMergedEntity};
use super::outcome::WorthQueryMergePreview;
use super::resolution::WorthQueryResolvedSide;
use crate::domain_computation::primary_graph::workflow::merge::WorkflowHistoryChange;

/// The packet's encoding version. A packet of another version never equals one
/// of this.
pub const WORTH_QUERY_REVIEW_PACKET_VERSION: u16 = 1;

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
}

/// One sealed merge draft, as its approver is shown it.
#[derive(Clone, Debug)]
pub struct WorthQueryReviewPacket {
    heads: WorthQueryReviewHeads,
    bases: Vec<CompositeCommitIdentity>,
    changes: Vec<WorthQuerySemanticChange>,
    resolved: Vec<(u32, WorthQueryResolvedSide)>,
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
        resolved: impl IntoIterator<Item = (u32, WorthQueryResolvedSide)>,
    ) -> Option<Self> {
        if preview.scope_filtered() || !preview.conflicts().is_empty() {
            return None;
        }
        let mut bases = preview.bases().to_vec();
        bases.sort_unstable_by_key(CompositeCommitIdentity::ordinal);
        let mut resolved: Vec<_> = resolved.into_iter().collect();
        resolved.sort_unstable_by_key(|(index, _)| *index);
        let changes = preview.changes().to_vec();
        let canonical = canonical_bytes(&heads, &bases, &changes, &resolved);
        let digest = digest(&canonical);
        Some(Self {
            heads,
            bases,
            changes,
            resolved,
            digest,
            canonical_len: canonical.len(),
            authorization: None,
        })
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
    pub fn resolved_conflicts(&self) -> &[(u32, WorthQueryResolvedSide)] {
        &self.resolved
    }

    /// Packets are of whole products only.
    pub const fn scope_filtered(&self) -> bool {
        false
    }

    /// The canonical bytes bound by the digest, before archive framing.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        canonical_bytes(&self.heads, &self.bases, &self.changes, &self.resolved)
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
    resolved: &[(u32, WorthQueryResolvedSide)],
) -> Vec<u8> {
    let heads = [
        heads.target_branch,
        heads.target_revision,
        heads.target_head.ordinal(),
        heads.source_branch,
        heads.source_head.ordinal(),
    ];
    let bases: Vec<_> = bases.iter().map(CompositeCommitIdentity::ordinal).collect();
    encoded_packet(heads, &bases, (changes, None), resolved)
}

/// A packet's canonical bytes. Where `imported` is given, records it stands for
/// are named as the Home that archived them names them.
pub(super) fn encoded_packet(
    heads: [u64; 5],
    bases: &[u64],
    (changes, imported): (
        &[WorthQuerySemanticChange],
        Option<&WorthQueryImportedRecords>,
    ),
    resolved: &[(u32, WorthQueryResolvedSide)],
) -> Vec<u8> {
    let mut out = Canonical(Vec::new(), imported);
    out.bytes(PACKET_DOMAIN);
    out.bytes(&WORTH_QUERY_REVIEW_PACKET_VERSION.to_le_bytes());
    heads.into_iter().for_each(|head| out.u64(head));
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
    out.count(resolved.len());
    for (index, side) in resolved {
        out.u64(u64::from(*index));
        out.tag(side.code());
    }
    // Packets are of whole products only.
    out.tag(0);
    out.0
}

/// Every part's length precedes it, so no two encodings share bytes.
pub(super) struct Canonical<'a>(
    pub(super) Vec<u8>,
    pub(super) Option<&'a WorthQueryImportedRecords>,
);

impl Canonical<'_> {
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

    pub(super) fn change(&mut self, change: &WorthQuerySemanticChange) {
        let imported = self.1;
        match change {
            WorthQuerySemanticChange::Entity {
                entity,
                change,
                values,
            } => {
                self.tag(0);
                self.entity(entity);
                self.tag(record_change(*change));
                // A record's fields by their columns, whatever order it held them in.
                let mut fields: Vec<Vec<u8>> = (values.iter())
                    .map(|(column, value)| {
                        let mut field = Canonical(Vec::new(), imported);
                        field.column(column);
                        field.value(Some(value));
                        field.0
                    })
                    .collect();
                fields.sort_unstable();
                self.count(fields.len());
                fields.iter().for_each(|field| self.bytes(field));
            }
            WorthQuerySemanticChange::Field {
                entity,
                column,
                before,
                after,
                ..
            } => {
                self.tag(1);
                self.entity(entity);
                self.column(column);
                self.value(before.as_ref());
                self.value(after.as_ref());
            }
            WorthQuerySemanticChange::Relation {
                relation,
                from,
                to,
                change,
                ..
            } => {
                self.tag(2);
                self.bytes(relation.as_bytes());
                self.entity(from);
                self.entity(to);
                self.tag(record_change(*change));
            }
            WorthQuerySemanticChange::RelationField {
                relation,
                kind,
                from,
                to,
                column,
                before,
                after,
                ..
            } => {
                self.tag(5);
                self.tag(u8::from(relation.is_some()));
                if let Some(id) = relation {
                    self.u64(u64::from(id.partition_id.0));
                    self.u64(id.local_slot_value());
                    self.u64(u64::from(id.generation_value()));
                }
                self.bytes(kind.as_bytes());
                self.entity(from);
                self.entity(to);
                self.column(column);
                self.value(before.as_ref());
                self.value(after.as_ref());
            }
            WorthQuerySemanticChange::Naming { name, change } => {
                use super::change::WorthQueryNamingChange as Naming;
                self.tag(4);
                self.name_key(*name);
                self.tag(match change {
                    Naming::Bound => 0,
                    Naming::Ended => 1,
                    Naming::Rebound => 2,
                    Naming::SplitInto { .. } => 3,
                    Naming::MergedInto { .. } => 4,
                    Naming::GroupRepartitioned => 5,
                });
                match change {
                    Naming::SplitInto { successors } => {
                        self.count(successors.len());
                        successors.iter().for_each(|name| self.name_key(*name));
                    }
                    Naming::MergedInto { successor } => self.name_key(*successor),
                    _ => {}
                }
            }
            WorthQuerySemanticChange::Workflow {
                workflow,
                subject,
                change,
            } => {
                self.tag(3);
                self.bytes(workflow.as_bytes());
                self.tag(u8::from(subject.is_some()));
                if let Some(subject) = subject {
                    self.entity(subject);
                }
                self.tag(workflow_change(*change));
            }
        }
    }
}

const fn record_change(change: WorthQueryRecordChange) -> u8 {
    match change {
        WorthQueryRecordChange::Added => 0,
        WorthQueryRecordChange::Removed => 1,
        WorthQueryRecordChange::Moved => 2,
    }
}

const fn workflow_change(change: WorkflowHistoryChange) -> u8 {
    match change {
        WorkflowHistoryChange::Enrolled => 0,
        WorkflowHistoryChange::Progressed => 1,
        WorkflowHistoryChange::Ended => 2,
        WorkflowHistoryChange::Withdrawn => 3,
        WorkflowHistoryChange::Redefined => 4,
    }
}

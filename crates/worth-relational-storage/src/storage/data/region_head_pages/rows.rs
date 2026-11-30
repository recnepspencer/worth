//! One arena image row as a value, so pages move whole rows between images.
use std::collections::BTreeMap;
use std::marker::PhantomData;

use crate::identity::data::{KindId, VersionId};
use crate::storage::data::partition_checkpoint_image::{
    DurableBitSet, RecordArenaCheckpointImage, RecordArenaCheckpointKind,
};
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::storage::data::{RecordLifecycleState, RelationalFieldRevision};
use crate::symbols::data::Symbol;

/// Every column value of one physical row of a checkpoint arena image.
pub struct ArenaImageRow<K: RecordArenaCheckpointKind> {
    pub slot: u64,
    pub generation: u32,
    pub lifecycle: RecordLifecycleState,
    pub kind_id: Option<KindId>,
    pub metadata_history: Vec<K::MetaImage>,
    pub created_at: VersionId,
    pub retired_at: Option<VersionId>,
    pub aspect_versions: BTreeMap<Symbol, u64>,
    pub field_revisions: Option<BTreeMap<(Symbol, Symbol), RelationalFieldRevision>>,
    pub extra: K::ExtraImage,
    pub diagnostics_enrichment: BTreeMap<Symbol, String>,
    pub branch_pins: u32,
    pub replay_pins: u32,
    pub snapshot_pins: u32,
}

/// The rows of `image` in physical order with its two bitsets. Refuses an
/// image whose columns disagree in length; an empty `slots` column means the
/// dense identity directory.
pub fn take_rows<K: RecordArenaCheckpointKind>(
    image: &mut RecordArenaCheckpointImage<K>,
) -> Result<(Vec<ArenaImageRow<K>>, DurableBitSet, DurableBitSet), Cause> {
    let n = image.generations.len();
    let lengths = [
        image.lifecycle.len(),
        image.kind_ids.len(),
        image.metadata_history.len(),
        image.created_at.len(),
        image.retired_at.len(),
        image.aspect_versions.len(),
        image.field_revisions.len(),
        image.extra.len(),
        image.diagnostics_enrichment.len(),
        image.branch_pins.len(),
        image.replay_pins.len(),
        image.snapshot_pins.len(),
    ];
    let slots = std::mem::take(&mut image.slots);
    if lengths.iter().any(|len| *len != n) || !(slots.is_empty() || slots.len() == n) {
        return Err(Cause::Damaged);
    }
    if !image.free_list.is_empty() {
        return Err(Cause::Damaged);
    }
    let mut slots = slots.into_iter();
    let mut generations = std::mem::take(&mut image.generations).into_iter();
    let mut lifecycle = std::mem::take(&mut image.lifecycle).into_iter();
    let mut kind_ids = std::mem::take(&mut image.kind_ids).into_iter();
    let mut metadata = std::mem::take(&mut image.metadata_history).into_iter();
    let mut created = std::mem::take(&mut image.created_at).into_iter();
    let mut retired = std::mem::take(&mut image.retired_at).into_iter();
    let mut aspects = std::mem::take(&mut image.aspect_versions).into_iter();
    let mut fields = std::mem::take(&mut image.field_revisions).into_iter();
    let mut extra = std::mem::take(&mut image.extra).into_iter();
    let mut diagnostics = std::mem::take(&mut image.diagnostics_enrichment).into_iter();
    let mut branch = std::mem::take(&mut image.branch_pins).into_iter();
    let mut replay = std::mem::take(&mut image.replay_pins).into_iter();
    let mut snapshot = std::mem::take(&mut image.snapshot_pins).into_iter();
    let mut rows = Vec::new();
    rows.try_reserve_exact(n)
        .map_err(|_| Cause::MemoryExhausted)?;
    for physical in 0..n as u64 {
        let missing = || Cause::Damaged;
        rows.push(ArenaImageRow {
            slot: slots.next().unwrap_or(physical),
            generation: generations.next().ok_or_else(missing)?,
            lifecycle: lifecycle.next().ok_or_else(missing)?,
            kind_id: kind_ids.next().ok_or_else(missing)?,
            metadata_history: metadata.next().ok_or_else(missing)?,
            created_at: created.next().ok_or_else(missing)?,
            retired_at: retired.next().ok_or_else(missing)?,
            aspect_versions: aspects.next().ok_or_else(missing)?,
            field_revisions: fields.next().ok_or_else(missing)?,
            extra: extra.next().ok_or_else(missing)?,
            diagnostics_enrichment: diagnostics.next().ok_or_else(missing)?,
            branch_pins: branch.next().ok_or_else(missing)?,
            replay_pins: replay.next().ok_or_else(missing)?,
            snapshot_pins: snapshot.next().ok_or_else(missing)?,
        });
    }
    let live = std::mem::replace(&mut image.live_bitset, empty_bitset());
    let reclaimable = std::mem::replace(&mut image.reclaimable_bitset, empty_bitset());
    Ok((rows, live, reclaimable))
}

/// The image of `rows` in the given order, with an explicit slot directory.
pub fn image_of<K: RecordArenaCheckpointKind>(
    rows: Vec<ArenaImageRow<K>>,
    live: DurableBitSet,
    reclaimable: DurableBitSet,
) -> RecordArenaCheckpointImage<K> {
    let mut image = empty_image::<K>();
    for row in rows {
        image.slots.push(row.slot);
        image.generations.push(row.generation);
        image.lifecycle.push(row.lifecycle);
        image.kind_ids.push(row.kind_id);
        image.metadata_history.push(row.metadata_history);
        image.created_at.push(row.created_at);
        image.retired_at.push(row.retired_at);
        image.aspect_versions.push(row.aspect_versions);
        image.field_revisions.push(row.field_revisions);
        image.extra.push(row.extra);
        image
            .diagnostics_enrichment
            .push(row.diagnostics_enrichment);
        image.branch_pins.push(row.branch_pins);
        image.replay_pins.push(row.replay_pins);
        image.snapshot_pins.push(row.snapshot_pins);
    }
    image.live_bitset = live;
    image.reclaimable_bitset = reclaimable;
    image
}

pub fn empty_image<K: RecordArenaCheckpointKind>() -> RecordArenaCheckpointImage<K> {
    RecordArenaCheckpointImage {
        slots: Vec::new(),
        generations: Vec::new(),
        lifecycle: Vec::new(),
        kind_ids: Vec::new(),
        metadata_history: Vec::new(),
        created_at: Vec::new(),
        retired_at: Vec::new(),
        aspect_versions: Vec::new(),
        field_revisions: Vec::new(),
        extra: Vec::new(),
        diagnostics_enrichment: Vec::new(),
        branch_pins: Vec::new(),
        replay_pins: Vec::new(),
        snapshot_pins: Vec::new(),
        live_bitset: empty_bitset(),
        reclaimable_bitset: empty_bitset(),
        free_list: Vec::new(),
        marker: PhantomData,
    }
}

pub fn empty_bitset() -> DurableBitSet {
    DurableBitSet {
        words: Vec::new(),
        sparse_words: Vec::new(),
    }
}

/// Nonzero `(word, bits)` pairs of a durable bitset, read exactly as
/// readmission restores it: the sparse encoding when present (its last value
/// per word), otherwise the dense words.
pub fn bitset_words(bits: &DurableBitSet) -> Vec<(u64, u64)> {
    let words: BTreeMap<u64, u64> = if bits.sparse_words.is_empty() {
        bits.words
            .iter()
            .enumerate()
            .map(|(index, word)| (index as u64, *word))
            .collect()
    } else {
        bits.sparse_words.iter().copied().collect()
    };
    words.into_iter().filter(|(_, word)| *word != 0).collect()
}

/// A sparse-encoded bitset of exactly `words`.
pub fn sparse_bitset(words: Vec<(u64, u64)>) -> DurableBitSet {
    DurableBitSet {
        words: Vec::new(),
        sparse_words: words,
    }
}

//! The structural three-way merge of branch rows. Keys are aspect-granular
//! and every declared field is its own aspect, so edits of different
//! fields of one entity never meet, and resolving one field's conflict
//! never touches a sibling. A key both sides changed differently merges by
//! its aspect's declared law through worth-merge's verified kernels
//! (counter, last-writer-wins, additive set, prefer-richer); lineage
//! records follow structural naming precedence; everything else is a
//! conflict unless a plan resolves it.
//!
//! A key's declared law decides before any equality does: a counter's
//! two equal deltas add, and a last-writer-wins rewrite of the base's
//! value at a newer stamp is a write the law weighs.
//!
//! A side whose atom for a key keeps the base's stamp has not changed it:
//! the Lamport merge clock makes every commit's clock exceed every
//! ancestor's, so along one history a rewrite always moves the stamp; a
//! stamp match is an O(1) skip, and only otherwise are cells compared. A
//! replayed commit's base is no ancestor of the target, so a replay skips
//! by stamp on the source side alone. The
//! target and the source are not one history (two concurrent commits can
//! share a stamp over different cells), so they are compared by value. A
//! merge leaves the target's atom unwritten only when that keeps the law
//! (`lamport_sound` in `proofs/lean/relational/FieldMergeClock.lean`):
//! the target and source hold one atom, or the source still holds every
//! base's stamp. Any other outcome equal to the target's cell is written
//! again at the merge clock, so no merge commit holds a stamp an ancestor
//! holds over another cell.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::AbilityId;
use worth_id::{CommitId, EntityId, HomeId, SchemaAspectId};
use worth_merge::MergePlan;
use worth_value::encode_column;

use super::manual::ManualMerge;
use super::SharedCounters;
use crate::rows::{Cell, ClusterSpec, RowKey, RowMergeMode, RowSpace, Scope, RESERVED_CLUSTERS};
use crate::schema::Schema;
use crate::Error;

pub use super::conflict::{ConflictKind, MergeConflict};

/// The plan subject naming the home a plan was made in: plain text, where
/// every row subject is an encoded row key led by its codec's wire tag.
const PLAN_HOME: &[u8] = b"worth.relational.merge_plan.home";

/// Which side's row a resolved conflict keeps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    Target,
    Source,
}

/// A caller's resolutions of previewed conflicts. Its [`MergePlan`] digest
/// names the merge it describes.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Resolutions(BTreeMap<Vec<u8>, Side>);

impl Resolutions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn choose(&mut self, conflict: &MergeConflict, side: Side) -> &mut Self {
        self.choose_key(&conflict.key, side);
        self
    }

    /// Resolves the conflict on `aspect` of `entity` (one declared field of
    /// an application entity) by `side`, wherever the entity is placed;
    /// the same choice as [`Resolutions::choose`] on its conflict.
    pub fn choose_aspect(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        side: Side,
    ) -> &mut Self {
        self.0.insert(aspect_subject(entity, aspect), side);
        self
    }

    /// These resolutions, with `more`'s for every conflict these leave
    /// unresolved.
    #[must_use]
    pub fn merged_with(mut self, more: &Self) -> Self {
        for (subject, side) in &more.0 {
            self.0.entry(subject.clone()).or_insert(*side);
        }
        self
    }

    /// The worth-merge plan these resolutions make for one merge in
    /// `home`. The plan names the home it was made in under a subject no
    /// row's can be, so a plan sealed in one home (an environment fork of
    /// another included) is never one another home honors.
    pub(crate) fn plan(
        &self,
        home: HomeId,
        target: CommitId,
        source: CommitId,
        bases: &[CommitId],
    ) -> Result<MergePlan, Error> {
        let mut plan = MergePlan::new(target, source, bases);
        plan.resolve(PLAN_HOME, &home.to_bytes())?;
        for (subject, side) in &self.0 {
            plan.resolve(
                subject,
                match side {
                    Side::Target => b"target",
                    Side::Source => b"source",
                },
            )?;
        }
        Ok(plan)
    }

    /// A rollback may confirm a manual source change, never drop part of it.
    pub(crate) fn keeps_source(&self) -> bool {
        self.0.values().all(|side| *side == Side::Source)
    }

    pub(crate) fn choose_key(&mut self, key: &RowKey, side: Side) {
        self.0.insert(subject(key), side);
    }

    pub(crate) fn choice(&self, key: &RowKey) -> Option<Side> {
        if self.0.is_empty() {
            return None;
        }
        self.0.get(&subject(key)).copied()
    }
}

/// The plan subject of `key`: an application aspect is named by its entity
/// and aspect alone, so a resolution never depends on where the entity is
/// placed; every other row by its whole key.
pub(crate) fn subject(key: &RowKey) -> Vec<u8> {
    match key.bundled() {
        true => aspect_subject(key.entity(), key.aspect()),
        false => encoded(key),
    }
}

fn aspect_subject(entity: EntityId, aspect: SchemaAspectId) -> Vec<u8> {
    encoded(&RowKey::new(Scope::Branch, 0, entity, aspect))
}

fn encoded(key: &RowKey) -> Vec<u8> {
    encode_column(key)
        .map(|bytes| bytes.into_vec())
        .unwrap_or_default()
}

/// The rows a merge writes onto the target, and what it could not decide.
#[derive(Clone, Default)]
pub(crate) struct MergeOutcome {
    pub(crate) writes: Vec<(RowKey, Option<Cell>)>,
    /// Replayed counters read at the target placement also need a fence.
    pub(crate) relocated_reads: Vec<RowKey>,
    pub(crate) conflicts: Vec<MergeConflict>,
    /// Every escalated manual row the resolutions resolved whose field
    /// names an ability its resolution needs.
    pub(crate) resolved: Vec<(RowKey, AbilityId)>,
}

/// The sides of a merge: every maximal common ancestor (one, unless the
/// history criss-crosses), the target and the source.
pub(crate) struct MergeSides<'a> {
    pub(crate) bases: &'a [RowSpace],
    pub(crate) target: &'a RowSpace,
    pub(crate) source: &'a RowSpace,
    /// How manual fields merge: escalated only by a branch merge.
    pub(crate) manual: ManualMerge<'a>,
    /// Whether the target descends from every base (a branch merge or an
    /// adoption); a replayed commit's base is no ancestor of the target.
    pub(crate) target_descends: bool,
    /// Picks, reverts and adoptions carry changes without joining histories.
    pub(crate) single_parent: bool,
}

/// Merges `keys` (every key either side changed since a base). Each key is
/// decided against every base; when the bases disagree on its outcome
/// (worth-merge's verified [`check_all_bases_agree`]) it is a conflict, so
/// a criss-cross never lets one arbitrary base revert the other's work.
pub(crate) fn merge_rows(
    schema: &Schema,
    sides: &MergeSides<'_>,
    keys: &BTreeSet<RowKey>,
    resolutions: &Resolutions,
    shared: &mut SharedCounters,
) -> Result<MergeOutcome, Error> {
    let mut outcome = MergeOutcome::default();
    let moves =
        super::placement::Placements::decide(schema, sides, keys, resolutions, &mut outcome)?;
    for key in keys {
        let result = sides.resolve(schema, key, &moves, resolutions, &mut outcome, shared)?;
        match result.resolution {
            Ok(Some(written)) => outcome.writes.push((result.key, written)),
            Ok(None) => {}
            Err(kind) => outcome.conflicts.push(MergeConflict::new(result.key, kind)),
        }
    }
    super::splits::settle_splits(schema, sides, keys, resolutions, &mut outcome)?;
    Ok(outcome)
}

/// Replay and rollback compare authored cells. The normal seal rebuilds
/// claims, holder indexes and derived outputs from the selected inputs.
pub(crate) fn authored(derived: &BTreeSet<SchemaAspectId>, key: &RowKey) -> Result<bool, Error> {
    Ok(ClusterSpec::of(key)?.merge == RowMergeMode::Raw
        && !(key.cluster() < RESERVED_CLUSTERS && derived.contains(&key.aspect())))
}

impl super::CommitNode {
    /// Replay admission and reconciliation use the same authored rows.
    pub(crate) fn authored_keys(
        &self,
        schema: &crate::schema::Schema,
    ) -> Result<BTreeSet<RowKey>, Error> {
        let derived = schema.derived().iter().map(|decl| decl.output).collect();
        let mut keys = BTreeSet::new();
        for write in self.writes.load()?.iter() {
            if authored(&derived, &write.key)? {
                keys.insert(write.key);
            }
        }
        Ok(keys)
    }
}

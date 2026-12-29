//! The rows of a merge its principal may not read. A manual field's condition reads the field's
//! base, target and source values; on a row the merging principal may not read at its placement
//! on the target or the source, the condition is never evaluated and the change escalates, so
//! neither a conflict, a landing nor a gate verdict ever turns on a value the principal may not
//! see (S8).

use super::{merge_inputs::MergeInputs, merge_inputs::Planning};
use std::{collections::BTreeSet, sync::Arc};
use worth_authz::{DisclosedOptional, RowRef, RowShape};
use worth_id::{BranchId, BranchMergePair, CommitId, EntityId};
use worth_relational::{GatePass, InvariantSetDigest, PreviewMergeOp};
/// Only a law refusal can concern a newly emitted entity, and a law
/// names exactly one row. Decide visibility before dropping its ancestry.
pub(super) enum MergePreviewOutcome {
    Ready(Tx),
    Blocked {
        conflicts: Vec<MergeConflict>,
        disclosed: Option<EntityId>,
    },
}

/// One three-way merge to work out on one root.
pub(super) struct Merge<'m> {
    pub(super) pass: &'m GatePass<PreviewMergeOp>,
    /// The request's own work, which every settlement of the preview spends.
    pub(super) work: &'m worth_exec::Work,
    pub(super) root: &'m Arc<DbRoot>,
    /// The target branch and the source head merged into it.
    pub(super) target: (BranchId, CommitId),
    pub(super) inputs: &'m MergeInputs,
    /// Whose preview it is, if a principal's.
    pub(super) reader: Option<Reader>,
    /// The rule-set stamp the source's rows carry.
    pub(super) carried: InvariantSetDigest,
    /// The keys whose manual conditions the merge may not judge: rows its reader may not read.
    pub(super) blind: &'m BTreeSet<RowKey>,
    /// What its reader observes, when it has one: only those claim
    /// collisions and producer refusals decide its answer.
    pub(super) observes: Option<Observes>,
}

use super::Home;
use crate::Error;
use worth_relational::{
    directory_key, is_lineage_row, lineage_key, preview_sees, source_record, ClusterSpec,
    ConflictKind, DbRoot, DirectoryRow, Draft, EmissionSource, MergeConflict, Observation,
    Observes, ReadView, Reader, Resolutions, RowKey, RowMergeMode, RowSpace, Scope, Side, Tx,
    PRESENCE, RESERVED_CLUSTERS,
};
impl Home {
    /// Keep unseen conflicts on the target. Only law conflicts on emitted
    /// rows were judged with the candidate and its ancestry available.
    pub(super) fn unseen_kept(
        &self,
        merge: &Merge<'_>,
        resolutions: &Resolutions,
        conflicts: Vec<MergeConflict>,
        disclosed: Option<EntityId>,
        (into, from): &(ReadView, ReadView),
    ) -> Result<(Vec<MergeConflict>, Option<Tx>), Error> {
        let (mut seen, mut unseen) = (Vec::new(), Resolutions::new());
        for conflict in conflicts {
            let visible = if is_lineage_row(&conflict.row_key()) {
                ReadView::lineage_visible(&conflict.row_key(), &[into, from], true)?
            } else if conflict.kind() == ConflictKind::Law
                && into.schema().emitted(conflict.entity().table())
            {
                disclosed == Some(conflict.entity())
            } else {
                // A blind manual change escalates without comparing values, but is told, as any
                // conflict is, only where its entity reads on every side it stands on.
                preview_sees(merge.observes.as_ref(), conflict.entity())?
            };
            match visible {
                true => seen.push(conflict),
                false => {
                    unseen.choose(&conflict, Side::Target);
                }
            }
        }
        if !seen.is_empty() || unseen == Resolutions::new() {
            return Ok((seen, None));
        }
        let assumed = resolutions.clone().merged_with(&unseen);
        Ok((
            seen,
            match self.merged_on(merge, &assumed, Planning::Compute)? {
                MergePreviewOutcome::Ready(tx) => Some(tx),
                MergePreviewOutcome::Blocked { .. } => None,
            },
        ))
    }
    /// A replay reads the original second parent through the branch that
    /// admitted the replay, even when the original source has since moved.
    pub(super) fn disclose_disputes(
        &self,
        tx: &Tx,
        reader: Reader,
        source: BranchId,
        revision: Option<CommitId>,
    ) -> Result<(), Error> {
        if tx.derived_conflicts().is_empty() {
            return Ok(());
        }
        let pair = BranchMergePair {
            target: tx.branch(),
            source,
        };
        let root = tx.opening_root();
        let (target, mut incoming) = self.views_of(root, pair, reader)?;
        if let Some(commit) = revision {
            incoming = ReadView::at(
                tx.schema().clone(),
                root.clone(),
                incoming.audience(),
                Some(commit),
            )?;
        }
        for dispute in tx.derived_conflicts() {
            if !dispute.visible(&[&target, &incoming])? {
                return Err(Error::ReleaseUnavailable);
            }
        }
        Ok(())
    }

    /// The audience's views of `target` and `source` on `root`.
    pub(super) fn views_of(
        &self,
        root: &Arc<DbRoot>,
        BranchMergePair { target, source }: BranchMergePair,
        reader: Reader,
    ) -> Result<(ReadView, ReadView), Error> {
        let now = self.now()?;
        let view = |branch| {
            let audience = reader.on(branch, now);
            ReadView::at(self.shared.schema.clone(), root.clone(), audience, None)
        };
        Ok((view(target)?, view(source)?))
    }
    /// Every key of `keys` the audience of `views` sees the merge change: a row merged row by
    /// row whose cell differs between the target head (`rows.0`) and the source (`rows.1`),
    /// every entity it belongs to (both ends of an edge) standing on one of them and readable
    /// wherever it stands. A row keyed by no entity, a rebuilt index and a row the source wrote
    /// and dropped again are never seen.
    pub(super) fn visible_keys(
        &self,
        (into, from): &(ReadView, ReadView),
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
    ) -> Result<BTreeSet<RowKey>, Error> {
        let mut visible = BTreeSet::new();
        'keys: for key in keys {
            let spec = ClusterSpec::of(key)?;
            // Cells, not versions: when the source wrote a row says nothing.
            let (before, after) = (rows.0.get(key)?, rows.1.get(key)?);
            if self.shared.schema.emitted_row(key)
                || spec.merge != RowMergeMode::Raw
                || before.as_ref().map(|row| row.cell()) == after.as_ref().map(|row| row.cell())
            {
                continue;
            }
            if is_lineage_row(key) {
                if ReadView::lineage_visible(key, &[into, from], false)? {
                    visible.insert(*key);
                }
                continue;
            }
            let entities: Vec<EntityId> = spec.endpoints.of(key).into_iter().flatten().collect();
            if entities.is_empty() {
                continue;
            }
            for entity in entities {
                let directory = directory_key(entity);
                let stands = rows.0.get(&directory)?.is_some() || rows.1.get(&directory)?.is_some();
                if !(stands && readable(into, rows.0, entity)? && readable(from, rows.1, entity)?) {
                    continue 'keys;
                }
            }
            visible.insert(*key);
        }
        Ok(visible)
    }
    /// Every key of `keys` on an aspect with manual fields whose entity the audience of `views`
    /// may not read where it stands on the target head (`rows.0`) or the source (`rows.1`).
    pub(super) fn blind_keys(
        &self,
        (into, from): &(ReadView, ReadView),
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
    ) -> Result<BTreeSet<RowKey>, Error> {
        let schema = &self.shared.schema;
        let mut blind = BTreeSet::new();
        for key in keys {
            let manual = key.scope() == Scope::Branch
                && key.cluster() < RESERVED_CLUSTERS
                && schema
                    .aspect(key.aspect())
                    .is_ok_and(|decl| !decl.manual_rule().is_none());
            if !manual {
                continue;
            }
            let entity = key.entity();
            if !(readable(into, rows.0, entity)? && readable(from, rows.1, entity)?) {
                blind.insert(*key);
            }
        }
        Ok(blind)
    }
}

/// What the audience of `views` observes of a merge of the source rows `rows.1` into the target
/// head `rows.0`: `aspect` of `entity` where the entity stands on either side, never withheld
/// there. A merge preview's claim collisions and producer refusals decide the audience's answer
/// only where it observes them, so a key part or a producer input it may not see never turns its
/// preview (S8). Its views share `views`' evidence.
pub(super) fn observing(
    (into, from): &(ReadView, ReadView),
    (head, source): (&RowSpace, &RowSpace),
) -> Result<Observes, Error> {
    let sides = [
        (into.answer_on(into.branch())?, head.clone()),
        (from.answer_on(from.branch())?, source.clone()),
    ];
    Ok(Arc::new(move |entity, input| {
        let [(target, _), _] = &sides;
        let (aspect, draft) = match input {
            Observation::Field(aspect, draft) => (aspect, draft),
            Observation::Retired(name) => {
                return ReadView::lineage_visible(&lineage_key(name), &[target], false)
            }
            Observation::Class(candidate) => {
                for (view, rows) in &sides {
                    if !readable(view, rows, entity)? {
                        return Ok(false);
                    }
                }
                return readable_over(target, candidate, entity);
            }
        };
        let mut stands = false;
        for (view, rows) in &sides {
            if rows.get(&directory_key(entity))?.is_none() {
                continue;
            }
            stands = true;
            if aspect == PRESENCE {
                if !view.exists(entity)? {
                    return Ok(false);
                }
                continue;
            }
            match view.fields(entity, &[aspect])? {
                Some((_, verdicts))
                    if !verdicts
                        .iter()
                        .any(|verdict| matches!(verdict, DisclosedOptional::Withheld)) => {}
                _ => return Ok(false),
            }
        }
        let Some(candidate) = draft else {
            return Ok(stands);
        };
        // Even a surviving key may now depend on a hidden subject or
        // stand in a different scope. Its head alone cannot disclose it.
        let emitted = target.schema().emitted(entity.table());
        if !emitted && (!stands || aspect != PRESENCE) {
            return Ok(stands);
        }
        let Some(cell) = candidate.peek(&directory_key(entity))? else {
            return Ok(false);
        };
        let scope = DirectoryRow::decode(&cell)?.scope;
        if !emitted {
            return target.may_see(entity, scope);
        }
        let shape = target.shape(aspect)?;
        for (view, _) in &sides {
            let observed = view.disclose(|disclosure| {
                Observation::allows_field(disclosure, RowRef::new(entity, scope), &shape)
            })?;
            if !observed {
                return Ok(false);
            }
        }
        observes_sources(&sides, candidate, entity)
    }))
}

/// A child cannot disclose a hidden input. Follow one reverse
/// ownership key per level, including parents already on a head.
fn observes_sources(
    sides: &[(ReadView, RowSpace); 2],
    candidate: &Draft,
    mut child: EntityId,
) -> Result<bool, Error> {
    let [(target, _), _] = sides;
    for _ in target.schema().derived() {
        let cell = candidate
            .peek(&source_record(child))?
            .ok_or(Error::Corrupt("missing emitted row source"))?;
        let parent = EmissionSource::decode(&cell)?.subject;
        let mut stands = false;
        for (view, head) in sides {
            if let Some(at) = head.placement(parent)? {
                stands = true;
                if !view.may_see(parent, at.scope)? {
                    return Ok(false);
                }
            }
        }
        if !target.schema().emitted(parent.table()) {
            return Ok(stands);
        }
        if !stands {
            let Some(cell) = candidate.peek(&directory_key(parent))? else {
                return Ok(false);
            };
            let at = DirectoryRow::decode(&cell)?;
            for (view, _) in sides {
                if !view.may_see(parent, at.scope)? {
                    return Ok(false);
                }
            }
        }
        child = parent;
    }
    Err(Error::Corrupt("cyclic emitted row sources"))
}

/// Whether `view`'s audience reads `entity` where it stands on `rows`; an
/// entity absent there has nothing to read.
pub(super) fn readable(view: &ReadView, rows: &RowSpace, entity: EntityId) -> Result<bool, Error> {
    match rows.get(&directory_key(entity))? {
        None => Ok(true),
        Some(row) => view.may_see(entity, DirectoryRow::decode(row.cell())?.scope),
    }
}

/// Whether `view`'s audience would see `entity` where it stands on `rows` were they its branch's
/// head: rows no commit holds yet, decided by the grants and relations they hold.
pub(super) fn readable_over(
    view: &ReadView,
    rows: &RowSpace,
    entity: EntityId,
) -> Result<bool, Error> {
    let Some(row) = rows.get(&directory_key(entity))? else {
        return Ok(true);
    };
    let placed = RowRef::new(entity, DirectoryRow::decode(row.cell())?.scope);
    view.disclose_over(rows, |disclosure| {
        Ok(disclosure.row(placed, &RowShape::new([]))?.is_visible())
    })
}

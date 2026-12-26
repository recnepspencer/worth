//! One directed reconciliation for picking, reapplying and reverting.
use super::{custody_admits, ReplayAs, Replayed};
use crate::merge_touches::{restamp_again, touched_rows, Changes, Writes};
use crate::source_read::{read_protected, read_source};
use crate::{Error, Home};
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_authz::Audience;
use worth_id::{CommitId, EntityId};
use worth_relational::{
    directory_key, ClusterSpec, CommitNode, CommitOp, GatePass, MergeConflict, ReadView,
    Resolutions, RowKey, RowMergeMode, RowRead, RowSpace, Scope, SharedCounters, StoredCell, Tx,
};

pub(super) struct Plan {
    pub tx: Tx,
    pub node: Arc<CommitNode>,
    pub before: CommitId,
    pub conflicts: Vec<MergeConflict>,
    pub restamped: Vec<(RowKey, Option<StoredCell>)>,
}

pub(super) fn review_views(
    tx: &Tx,
    head: &ReadView,
    selected: CommitId,
    before: CommitId,
) -> Result<[ReadView; 3], Error> {
    let base = ReadView::at(
        tx.schema().clone(),
        tx.opening_root().clone(),
        head.audience(),
        Some(selected),
    )?;
    let parent = base.revision(before)?;
    Ok([head.revision(head.commit())?, base, parent])
}

impl Home {
    pub(super) fn plan_replay<Op: CommitOp>(
        &self,
        pass: &GatePass<Op>,
        mut tx: Tx,
        (commit, replayed): (CommitId, Replayed),
        by: Option<ReplayAs>,
        choices: &Resolutions,
        review: Option<&ReadView>,
    ) -> Result<Plan, Error> {
        let reader_on = |by: ReplayAs, at| {
            review.map_or_else(
                || Audience::new(by.actor, by.source, at),
                ReadView::audience,
            )
        };
        let root = Arc::clone(tx.opening_root());
        let node = match by {
            None => root.commit(commit)?,
            Some(by) => {
                let policy = tx.schema().policy().clone();
                let reader = reader_on(by, self.now()?);
                tx.with_facts(|facts| pass.clear_source_read(facts, &policy, reader))??;
                root.branch_commit(by.source, commit)?
            }
        };
        let reverting = replayed == Replayed::Revert;
        let (advancing, kind) = replayed.advancing(&node)?;
        let parent = *node
            .parents
            .first()
            .ok_or(Error::Schema("the root commit changes nothing"))?;
        let parent = root.commit(parent)?;
        let (before, after) = (&parent.snapshot.rows, &node.snapshot.rows);
        let writes = node.writes.load()?;
        let mut keys = (writes.iter().filter(|write| !write.restamped))
            .map(|write| write.key)
            .collect();
        let shared = SharedCounters::replay(
            &root.graph,
            tx.opening_ref().head,
            &node,
            kind,
            tx.schema(),
            &mut keys,
        )?;
        // Placement chooses a whole bundle. A lifecycle choice can name
        // an aspect added after the selected commit created the entity.
        let mut extra = BTreeSet::new();
        let mut visited = BTreeSet::new();
        for entity in keys.iter().map(RowKey::entity) {
            if choices == &Resolutions::new() || !visited.insert(entity) {
                continue;
            }
            let whole = choices.choice(&directory_key(entity)).is_some();
            for side in [tx.branch_draft().base(), before] {
                if let Some(at) = side.placement(entity)? {
                    let range = RowKey::entity_range(Scope::Branch, at.cluster, entity);
                    side.scan(&range, |key, _| {
                        if whole || choices.choice(key).is_some() {
                            extra.insert(*key);
                        }
                    })?;
                }
            }
        }
        keys.extend(extra);
        let views = review
            .map(|head| review_views(&tx, head, commit, parent.id))
            .transpose()?;
        let mut cleanup = BTreeSet::new();
        let mut unverified = BTreeSet::new();
        for write in writes.iter() {
            let key = write.key;
            let row = key.entity();
            if write.phase != worth_relational::AUTHORED
                && tx.schema().authored_witnesses(row.table())
                && (key.bundled() || key == directory_key(row))
            {
                cleanup.insert(key);
                if replayed == Replayed::Pick && after.placement(row)?.is_some() {
                    unverified.insert(row);
                }
            }
        }
        if !unverified.is_empty() {
            verify_retirements(&tx, after, &mut unverified)?;
            cleanup.retain(|key| !unverified.contains(&key.entity()));
        }
        let mut told = BTreeSet::new();
        if let Some(by) = by {
            // The replay carries the commit's rows out of the source: the
            // actor must read every one of them there, as a merge would.
            let sides = if reverting {
                [after, before]
            } else {
                [before, after]
            };
            // Keep the complete delta for reconciliation. A detached
            // edge or retired name needs admission even in an output phase.
            let mut judged = Changes::between(sides)
                .with_authored(&unverified)
                .authority_keys(tx.schema(), &keys)?;
            for write in writes.iter() {
                if judged.contains(&write.key)
                    && !tx.schema().needs_admission(
                        &write.key,
                        write.phase == worth_relational::AUTHORED
                            || unverified.contains(&write.key.entity()),
                    )?
                {
                    judged.to_mut().remove(&write.key);
                }
            }
            let rows = Writes::merging(tx.schema(), &judged, sides)?.touched();
            let reader = reader_on(by, self.now()?);
            read_source(&mut tx, reader, &root.head(by.source)?.snapshot.rows, &rows)?;
            if tx.schema().has_floors() {
                for side in [before, after] {
                    read_protected(&mut tx, reader, side, &judged)?;
                }
            }
            if let Some(views) = &views {
                for key in judged.iter() {
                    // Rebuilt indexes (e.g. name scopes) disclose through their owning rows.
                    if ClusterSpec::of(key)?.merge == RowMergeMode::Raw
                        && !ReadView::merge_choice_visible(&views.each_ref(), key)?
                    {
                        return Err(Error::UnknownCommit(commit));
                    }
                }
            }
            told = judged.into_owned();
        }
        // Only past the source read: that the commit sent an effect is a
        // fact about its rows, told to no actor who may not read them.
        custody_admits(&root, &node, reverting)?;
        let rows = match replayed {
            Replayed::Revert => (std::slice::from_ref(after), before),
            Replayed::Pick | Replayed::Reapply => (std::slice::from_ref(before), after),
        };
        // The replay's own clock (a re-applied merge's Lamport clock
        // included) stamps every row it writes, the merged ones too.
        tx.record_movement(kind);
        tx.set_advance(advancing);
        let merged = self.three_way_on(
            &mut tx,
            Changes::from_bases(rows.0, rows.1),
            &keys,
            (choices, &BTreeSet::new()),
            shared,
            crate::merge_inputs::Planning::Replay(cleanup),
        );
        if !matches!(&merged, Ok(conflicts) if conflicts.is_empty())
            && let Some(by) = by
        {
            // S8: that the target changed a row since, how many, or a
            // law the replay breaks there is told only to an actor
            // reading there each row it writes and each conflicting one.
            told.extend(merged.iter().flatten().map(|c| c.row_key()));
            let target = tx.branch_draft().base().clone();
            let rows = touched_rows(&told, [&target, before, after])?;
            let reader = reader_on(by, self.now()?).on_branch(tx.branch());
            read_source(&mut tx, reader, &target, &rows)?;
        }
        let mut conflicts = merged?;
        if let Some(views) = &views {
            for conflict in &mut conflicts {
                if !ReadView::merge_choice_visible(&views.each_ref(), &conflict.row_key())? {
                    return Err(Error::UnknownCommit(commit));
                }
                conflict.identify([tx.branch_draft().base(), before])?;
            }
        }
        // Whoever authored the replayed commit stands behind this one too.
        tx.record_replay(node.id);
        // Only a join orders histories, so only it stamps the rows it keeps.
        let restamped = match replayed {
            Replayed::Reapply if conflicts.is_empty() => restamp_again(&mut tx, &writes, &keys)?,
            Replayed::Reapply | Replayed::Pick | Replayed::Revert => Vec::new(),
        };
        Ok(Plan {
            tx,
            node,
            before: parent.id,
            conflicts,
            restamped,
        })
    }
}

/// Only the target's own most recent retirement can justify a silent
/// restoration. A merge's second parent need never have landed its rows.
fn verify_retirements(
    tx: &Tx,
    source: &RowSpace,
    unverified: &mut BTreeSet<EntityId>,
) -> Result<(), Error> {
    let root = tx.opening_root();
    let mut node = root.commit(tx.opening_ref().head)?;
    let mut pending = unverified.clone();
    while let Some(&id) = node.parents.first() {
        let parent = root.commit(id)?;
        for write in node.writes.load()?.iter() {
            let row = write.key.entity();
            if write.key != directory_key(row) || !pending.remove(&row) {
                continue;
            }
            let prior = &parent.snapshot.rows;
            if write.phase != worth_relational::AUTHORED
                && Changes::between([prior, &node.snapshot.rows])
                    .retired(tx.schema(), &write.key)?
                && same_dependent(prior, source, row)?
            {
                unverified.remove(&row);
            }
        }
        if pending.is_empty() {
            break;
        }
        node = parent;
    }
    Ok(())
}

fn same_dependent(prior: &RowSpace, source: &RowSpace, row: EntityId) -> Result<bool, Error> {
    let Some(at) = prior.placement(row)? else {
        return Ok(false);
    };
    if prior.row(&directory_key(row))? != source.row(&directory_key(row))?
        || prior.witnessed_action(row)? != source.witnessed_action(row)?
    {
        return Ok(false);
    }
    let range = RowKey::entity_range(Scope::Branch, at.cluster, row);
    let bundle = |rows: &RowSpace| -> Result<_, Error> {
        let mut cells = Vec::new();
        rows.scan(&range, |key, atom| cells.push((*key, atom.cell().clone())))?;
        Ok(cells)
    };
    Ok(bundle(prior)? == bundle(source)?)
}

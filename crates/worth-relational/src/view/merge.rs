//! Field decisions reconstructed from a merge's immutable snapshots.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::{FieldAccess, RowShape};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_merge::MergeAdvance;
use worth_value::Value;

use super::{DisclosedLookup, ReadView};
use crate::git::{CommitKind, CommitNode, MergeDecision, MergeSides, SharedCounters};
use crate::naming::{lineage_key, LineageSource};
use crate::rows::{Cell, RowKey};
use crate::{CommitLifecycle, Error};

/// A disclosed decision and the branch that wrote the source parent.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldMerge {
    pub decision: MergeDecision,
    /// Absent if the branch no longer exists or its account is hidden.
    pub source_branch: Option<BranchId>,
}

enum MergeInputs {
    Branch(Vec<CommitId>),
    Replay {
        original: Arc<CommitNode>,
        candidates: Vec<CommitId>,
    },
}

impl ReadView {
    /// How this commit merged one disclosed field. An untouched field,
    /// hidden account or field, and a non-merge all answer alike.
    pub fn why_merged(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<FieldMerge>, Error> {
        if self.selected.kind != CommitKind::Merge || !self.reads_accounts()? {
            return Ok(None);
        }
        let Some((key, cell)) = self.merge_field(entity, aspect)? else {
            return Ok(None);
        };
        let [into, from] = self.selected.parents.as_slice() else {
            return Ok(None);
        };
        let target = self.root.commit(*into)?;
        let source = self.root.commit(*from)?;
        let decision = match self.merge_inputs(&source)? {
            MergeInputs::Branch(bases) => {
                let blind = BTreeSet::new();
                let shared = SharedCounters::between(
                    &self.root.graph,
                    (*into, *from),
                    &bases,
                    &self.schema,
                    &[key].into(),
                    false,
                )?;
                let bases = bases
                    .into_iter()
                    .map(|base| Ok(self.root.commit(base)?.snapshot.rows.clone()))
                    .collect::<Result<Vec<_>, Error>>()?;
                let sides = MergeSides {
                    bases: &bases,
                    target: &target.snapshot.rows,
                    source: &source.snapshot.rows,
                    manual: CommitLifecycle::MergeBranch
                        .transition()
                        .manual_merge(&blind),
                    target_descends: true,
                    single_parent: false,
                };
                self.decision(&sides, &key, &cell, shared)?
            }
            MergeInputs::Replay {
                original,
                candidates,
            } => {
                let explain =
                    |input: &CommitNode| self.replay_decision(&target, input, &key, &cell);
                let mut decision = explain(&original)?;
                // A replay can add only a subset of the original additions.
                // Prefer the original delta, then the newest matching input.
                for id in candidates {
                    if decision != Some(MergeDecision::ManualResolution) {
                        break;
                    }
                    if id != original.id {
                        decision = explain(self.root.commit(id)?.as_ref())?.or(decision);
                    }
                }
                decision
            }
        };
        let Some(decision) = decision else {
            return Ok(None);
        };
        Ok(Some(FieldMerge {
            decision,
            source_branch: self.disclosed_source(source.branch)?,
        }))
    }

    fn replay_decision(
        &self,
        target: &CommitNode,
        input: &CommitNode,
        key: &RowKey,
        cell: &[Value],
    ) -> Result<Option<MergeDecision>, Error> {
        if input
            .writes
            .load()?
            .binary_search_by(|w| w.key.cmp(key))
            .is_err()
        {
            return Ok(None);
        }
        let base = self
            .first_parent(input)?
            .ok_or(Error::Corrupt("merge without a parent"))?;
        let blind = BTreeSet::new();
        let sides = MergeSides {
            bases: std::slice::from_ref(&base.snapshot.rows),
            target: &target.snapshot.rows,
            source: &input.snapshot.rows,
            manual: CommitLifecycle::ReapplyMerge
                .transition()
                .manual_merge(&blind),
            target_descends: false,
            single_parent: false,
        };
        let shared =
            SharedCounters::replay_field(&self.root.graph, target.id, input, &self.schema, key)?;
        self.decision(&sides, key, cell, shared)
    }

    /// Commit accounts name the immediate replay input for attribution.
    /// Explain the original merge delta, following recorded links and
    /// recovering any missing links from the first-parent history.
    fn merge_inputs(&self, source: &CommitNode) -> Result<MergeInputs, Error> {
        let mut candidates = Vec::new();
        let mut origin = self.selected.clone();
        loop {
            if let Some(id) = origin.meta.account().and_then(|meta| meta.replayed_from) {
                let prior = self.root.commit(id)?;
                if prior.ordinal >= origin.ordinal || prior.parents.get(1) != Some(&source.id) {
                    return Err(Error::Corrupt("invalid merge replay origin"));
                }
                if candidates.is_empty() {
                    candidates.push(id);
                }
                origin = prior;
                continue;
            }
            let Some(&parent) = origin.parents.first() else {
                return Err(Error::Corrupt("merge without a parent"));
            };
            let (advance, bases) = self.root.graph.advance(parent, source.id)?;
            if advance == MergeAdvance::UpToDate
                && let Some(earlier) = self.first_merge(parent, source, &mut candidates)?
            {
                origin = earlier;
                continue;
            }
            if candidates.is_empty() {
                return Ok(MergeInputs::Branch(bases));
            }
            return Ok(MergeInputs::Replay {
                original: origin,
                candidates,
            });
        }
    }

    /// An ordinary merge makes no commit once the source is an ancestor.
    /// The earliest matching second parent identifies the merge that
    /// introduced the source. When the input is unknown, retain each
    /// matching commit ID in first-parent order, newest first.
    fn first_merge(
        &self,
        target: CommitId,
        source: &CommitNode,
        candidates: &mut Vec<CommitId>,
    ) -> Result<Option<Arc<CommitNode>>, Error> {
        let infer_input = candidates.is_empty();
        let mut original = None;
        let mut node = Some(self.root.commit(target)?);
        while let Some(commit) = node.filter(|c| c.generation > source.generation) {
            node = self.first_parent(&commit)?;
            if commit.kind == CommitKind::Merge && commit.parents.get(1) == Some(&source.id) {
                if infer_input {
                    candidates.push(commit.id);
                }
                original = Some(commit);
            }
        }
        Ok(original)
    }

    fn merge_field(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<(RowKey, Cell)>, Error> {
        let DisclosedLookup::Visible(at) = self.locate(entity)? else {
            return Ok(None);
        };
        let decl = self.schema.aspect(aspect)?;
        if decl.table() != entity.table()
            || self
                .schema
                .derived()
                .iter()
                .any(|output| output.output == aspect)
        {
            return Ok(None);
        }
        let visible = self.disclose(|disclosure| {
            let row = disclosure.row(at.row(), &decl.shape())?;
            Ok((0..decl.width()).all(|i| {
                matches!(
                    row.field_access(i),
                    FieldAccess::Observed | FieldAccess::Revealable
                )
            }))
        })?;
        if !visible {
            return Ok(None);
        }
        Ok(self.stored(&at, aspect)?.map(|cell| (at.key(aspect), cell)))
    }

    fn decision(
        &self,
        sides: &MergeSides<'_>,
        key: &RowKey,
        cell: &[Value],
        shared: SharedCounters,
    ) -> Result<Option<MergeDecision>, Error> {
        if let Some(decision) = sides.explain(&self.schema, key, self.rows(), shared)? {
            return Ok(Some(decision));
        }
        // A stable name reference can acquire a structural decision even
        // when the field's stored identity did not change.
        let [Value::Name(name)] = cell else {
            return Ok(None);
        };
        let mut reader = self;
        if let Some(record) = reader.record(**name)?
            && reader.visible(&record)?
        {
            return Ok(sides
                .explain(
                    &self.schema,
                    &lineage_key(**name),
                    self.rows(),
                    SharedCounters::default(),
                )?
                .filter(|why| *why == MergeDecision::LineagePrecedence));
        }
        Ok(None)
    }

    fn disclosed_source(&self, branch: BranchId) -> Result<Option<BranchId>, Error> {
        let audience = self.audience.on_branch(branch);
        match Self::at(self.schema.clone(), self.root.clone(), audience, None) {
            Ok(view) => Ok(view.reads_accounts()?.then_some(branch)),
            Err(Error::UnknownBranch(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn reads_accounts(&self) -> Result<bool, Error> {
        Ok(self
            .branch_disclosure(&RowShape::new([]))?
            .is_some_and(|row| row.is_visible()))
    }
}

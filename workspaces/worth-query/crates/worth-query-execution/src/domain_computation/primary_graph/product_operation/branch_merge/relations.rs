//! Relations against each base: single edges, and the members of sets.
use std::collections::{BTreeMap, BTreeSet};

use worth_merge_algebra::reconciler::{
    check_all_bases_agree, reconcile_field, ComparatorVerdict, FieldOutcome, FieldSides,
    MergePolicy, TagPresence,
};
use worth_merge_algebra::SignedDelta;
use worth_relational::facade::identity::{EntityId, KindId, RelationId};

use super::conflict::WorthQueryConflictKind as Kind;
use super::correspondence::Correspondence;
use super::policies::WorthQuerySetDiscipline;
use super::records::{CommitRecords, RelationState};
use super::WorthQueryBranchMergeDenial as Denial;

/// One relation on both heads and at each base. Endpoints are named as the
/// target names them.
pub(super) struct RelationSides {
    pub(super) target: Option<RelationState>,
    pub(super) source: Option<RelationState>,
    pub(super) bases: Vec<Option<RelationState>>,
}

impl RelationSides {
    pub(super) fn read(
        id: RelationId,
        target: &CommitRecords<'_>,
        source: &CommitRecords<'_>,
        bases: &[std::rc::Rc<CommitRecords<'_>>],
        correspondence: &Correspondence,
    ) -> Result<Self, Denial> {
        let in_target = |state: Option<RelationState>| {
            state.map(|state| RelationState {
                from: correspondence.in_target(state.from),
                to: correspondence.in_target(state.to),
                ..state
            })
        };
        Ok(Self {
            target: target.relation(id)?,
            source: in_target(source.relation(id)?),
            bases: bases
                .iter()
                .map(|base| Ok(in_target(base.relation(id)?)))
                .collect::<Result<_, Denial>>()?,
        })
    }

    /// Any state the relation has anywhere.
    pub(super) fn known(&self) -> Option<&RelationState> {
        self.target
            .as_ref()
            .or(self.source.as_ref())
            .or_else(|| self.bases.iter().flatten().next())
    }

    fn born_on_target(&self) -> bool {
        self.target.is_some() && self.source.is_none() && self.bases.iter().all(Option::is_none)
    }
}

/// One member of a set: a source and a target.
pub(super) type Edge = (KindId, EntityId, EntityId);

pub(super) fn edge(state: &RelationState) -> Edge {
    (state.kind, state.from, state.to)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RelationOutcome {
    Keep,
    Create,
    Delete,
    Retarget,
    Conflict(Kind),
    /// Each base gave its own answer.
    Disagreed,
}

/// What the merge does with a relation that is not a set's member.
pub(super) fn reconcile_relation(sides: &RelationSides) -> RelationOutcome {
    let mut answers = sides.bases.iter().map(|base| against(sides, base.as_ref()));
    let first = answers.next().unwrap_or(RelationOutcome::Keep);
    if answers.all(|answer| answer == first) {
        first
    } else {
        RelationOutcome::Disagreed
    }
}

fn against(sides: &RelationSides, base: Option<&RelationState>) -> RelationOutcome {
    match (base, &sides.target, &sides.source) {
        (base, Some(target), Some(source)) => {
            // A payload is written once, at birth.
            if target.fields != source.fields {
                return RelationOutcome::Conflict(Kind::BothModified);
            }
            let ends = |state: &RelationState| ends_image(state.from, state.to);
            let images = state_images(base.map(ends), Some(ends(target)), Some(ends(source)));
            match reconcile_field(MergePolicy::FailOnConflict, &images) {
                FieldOutcome::Target => RelationOutcome::Keep,
                FieldOutcome::Source => RelationOutcome::Retarget,
                _ => RelationOutcome::Conflict(Kind::BothModified),
            }
        }
        (None, None, Some(_)) => RelationOutcome::Create,
        (Some(before), Some(target), None) if before == target => RelationOutcome::Delete,
        (Some(_), Some(_), None) => RelationOutcome::Conflict(Kind::ModifyDelete),
        (Some(before), None, Some(source)) if before != source => {
            RelationOutcome::Conflict(Kind::DeleteModify)
        }
        _ => RelationOutcome::Keep,
    }
}

fn ends_image(from: EntityId, to: EntityId) -> Vec<u8> {
    [from, to]
        .into_iter()
        .flat_map(|id| {
            let mut image = id.partition_id.0.to_le_bytes().to_vec();
            image.extend(id.local_slot_value().to_le_bytes());
            image.extend(id.generation_value().to_le_bytes());
            image
        })
        .collect()
}

/// Edges the target added by itself. The source adding one of them too is one
/// edge, under the relation the target already holds.
pub(super) fn edges_born_on_target(relations: &[RelationSides]) -> BTreeSet<Edge> {
    relations
        .iter()
        .filter(|sides| sides.born_on_target())
        .filter_map(|sides| sides.target.as_ref().map(edge))
        .collect()
}

/// The touched adds of one set member. A relation is one add: its identity was
/// issued by exactly one commit, so it names that commit's event on every
/// branch that holds it.
pub(super) struct SetMember {
    pub(super) edge: Edge,
    pub(super) adds: Vec<RelationSides>,
}

pub(super) enum MemberChange {
    Settled {
        create: Vec<usize>,
        delete: Vec<usize>,
    },
    Conflict {
        bases_disagree: bool,
    },
}

pub(super) fn set_members(relations: Vec<RelationSides>) -> Vec<SetMember> {
    let mut members = BTreeMap::<Edge, Vec<RelationSides>>::new();
    for sides in relations {
        if let Some(state) = sides.known() {
            let edge = edge(state);
            members.entry(edge).or_default().push(sides);
        }
    }
    members
        .into_iter()
        .map(|(edge, adds)| SetMember { edge, adds })
        .collect()
}

impl SetMember {
    pub(super) fn reconcile(
        &self,
        discipline: WorthQuerySetDiscipline,
        bases: usize,
        relation: &str,
    ) -> Result<MemberChange, Denial> {
        let policy = match discipline {
            WorthQuerySetDiscipline::UnionOnly => MergePolicy::UnionOnlySet,
            WorthQuerySetDiscipline::TombstonedDelta(rule) => MergePolicy::TombstonedSet(rule),
        };
        let outcomes: Vec<_> = (0..bases)
            .map(|base| reconcile_field(policy, &self.presence(base)))
            .collect();
        if outcomes.contains(&FieldOutcome::SetRemovalForbidden) {
            return Err(Denial::SetRemovalForbidden {
                relation: relation.to_owned(),
            });
        }
        if !check_all_bases_agree(&outcomes) {
            return Ok(MemberChange::Conflict {
                bases_disagree: true,
            });
        }
        let FieldOutcome::Members(live) = &outcomes[0] else {
            return Ok(MemberChange::Conflict {
                bases_disagree: false,
            });
        };
        let kept = |add: &usize| live.binary_search(&(*add as u64)).is_ok();
        let held = |add: &usize| self.adds[*add].target.is_some();
        let adds = 0..self.adds.len();
        Ok(MemberChange::Settled {
            create: adds.clone().filter(|add| kept(add) && !held(add)).collect(),
            delete: adds.filter(|add| !kept(add) && held(add)).collect(),
        })
    }

    /// Tags are ranks, so they ascend.
    fn presence(&self, base: usize) -> FieldSides {
        let mut images = state_images(None, None, None);
        images.tags = (0_u64..)
            .zip(&self.adds)
            .map(|(tag, add)| TagPresence {
                tag,
                base: add.bases[base].is_some(),
                target: add.target.is_some(),
                source: add.source.is_some(),
            })
            .collect();
        images
    }
}

fn state_images(
    base: Option<Vec<u8>>,
    target: Option<Vec<u8>>,
    source: Option<Vec<u8>>,
) -> FieldSides {
    FieldSides {
        base,
        target,
        source,
        base_count: SignedDelta::ZERO,
        target_events: Vec::new(),
        source_events: Vec::new(),
        minimum: SignedDelta::ZERO,
        maximum: SignedDelta::ZERO,
        tags: Vec::new(),
        verdict: ComparatorVerdict::Conflict,
        exchanged_verdict: ComparatorVerdict::Conflict,
    }
}

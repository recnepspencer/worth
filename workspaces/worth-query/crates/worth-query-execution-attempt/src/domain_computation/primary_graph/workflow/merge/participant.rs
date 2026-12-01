//! What a merge does with each workflow the two sides touched.
use std::collections::BTreeSet;

use worth_merge_algebra::workflow::{decide_workflow, WorkflowSides, WorkflowVerdict};
use worth_relational::facade::identity::EntityId;

use super::evidence::{EvidenceMerge, WorkflowMergeSide, WorkflowStaleEvidence};
use super::history::{definitions, scope_changes, WorkflowHistoryChange};
use super::instance::{WorkflowInstanceNames, WorkflowInstances};
use super::scope::WorkflowScope;
use super::view::WorkflowView;
use super::WorkflowMergeDenial as Denial;
use crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout;

/// What the merge makes of the records a workflow is about.
pub trait WorkflowMergedRecords {
    /// Whether the merged records hold this one, under this identity.
    fn holds(&self, record: EntityId) -> Result<bool, Denial>;

    /// Whether no side holds this record under another identity.
    fn one_identity(&self, record: EntityId) -> bool;
}

/// How a change is used, where the merge is of one commit's change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowPatchUse {
    Applied,
    /// Its opposite is applied.
    Reverted,
}

/// Why an instance's histories do not merge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowDivergence {
    /// Each side ran it, or one ran what the other ended.
    BothProgressed,
    /// The merged records do not hold the record it is about.
    SubjectRemoved,
    /// The other side holds the record it is about under another identity.
    SubjectRemapped,
    /// Another live instance of the workflow is about the same record.
    PlaceTaken,
}

/// Why a merge may not carry an instance yet, or never.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowRefusal {
    /// An operation is in its owner's custody. It settles on the branch that issued
    /// it.
    OperationUnsettled,
    /// An approval's operation has not run. An approval opens it only on the branch
    /// it was given on.
    ApprovalUnperformed,
    /// The change would take back what a workflow recorded.
    HistoryCannotRewind,
}

/// One scope, decided.
#[derive(Debug)]
pub enum WorkflowDecision {
    /// The target's records stay as they are.
    Keep,
    /// The source's records of the scope become the target's.
    Carry,
    /// Both sides have a history of their own, or the merged records could not
    /// hold the instance.
    Diverged {
        instance: EntityId,
        cause: WorkflowDivergence,
    },
    /// The instance or the lineage could be carried, and may not be.
    Refused {
        of: EntityId,
        refusal: WorkflowRefusal,
    },
    /// An approval or its evidence does not stand after the merge.
    EvidenceStale(WorkflowStaleEvidence),
    /// Both sides changed the lineage's definitions.
    Redefined { lineage: EntityId },
}

/// Decides every scope of one merge.
pub struct WorkflowMergeParticipant<'s, 'a> {
    pub layout: &'s WorthQueryWorkflowLayout,
    pub target: &'s WorkflowView<'a>,
    pub source: &'s WorkflowView<'a>,
    /// What both sides are compared with.
    pub bases: &'s [WorkflowView<'a>],
    pub patch: Option<WorkflowPatchUse>,
    /// The target branch, as the instances that run on it name it.
    pub target_occurrence: u64,
}

/// Places in a lineage the merge has given out.
type Enrolled = BTreeSet<(EntityId, EntityId)>;

impl WorkflowMergeParticipant<'_, '_> {
    /// Complexity: O(the histories of the scopes' instances, and the live
    /// instances of each lineage one is enrolled in).
    pub fn decide(
        &self,
        scopes: &[WorkflowScope],
        merged: &dyn WorkflowMergedRecords,
    ) -> Result<Vec<WorkflowDecision>, Denial> {
        let mut enrolled = Enrolled::new();
        let decide = |scope| self.scope(scope, merged, &mut enrolled);
        scopes.iter().map(decide).collect()
    }

    /// What a carried scope changes on the target.
    pub fn carried_changes(
        &self,
        scope: &WorkflowScope,
    ) -> Result<Vec<(EntityId, WorkflowHistoryChange)>, Denial> {
        scope_changes(self.layout, scope, (self.target, self.source))
    }

    /// The names of an instance or a lineage, on whichever side holds it.
    pub fn names(&self, of: EntityId) -> Result<Option<WorkflowInstanceNames>, Denial> {
        let views = [self.target, self.source].into_iter().chain(self.bases);
        for view in views {
            let instances = WorkflowInstances {
                layout: self.layout,
                view,
            };
            if let Some(names) = instances.names(of)? {
                return Ok(Some(names));
            }
        }
        Ok(None)
    }

    fn scope(
        &self,
        scope: &WorkflowScope,
        merged: &dyn WorkflowMergedRecords,
        enrolled: &mut Enrolled,
    ) -> Result<WorkflowDecision, Denial> {
        for lineage in &scope.lineages {
            let sides = self.lineage_sides(*lineage)?;
            match decide_workflow(sides) {
                WorkflowVerdict::Keep => {}
                WorkflowVerdict::Carry => {
                    return Ok(match self.refuses_revert() {
                        Some(refusal) => WorkflowDecision::Refused {
                            of: *lineage,
                            refusal,
                        },
                        None => WorkflowDecision::Carry,
                    });
                }
                WorkflowVerdict::Diverged | WorkflowVerdict::EvidenceStale => {
                    return Ok(WorkflowDecision::Redefined { lineage: *lineage });
                }
            }
        }
        self.instances(scope, merged, enrolled)
    }

    /// Instances one continues the other by change together, so one verdict is
    /// every one's.
    fn instances(
        &self,
        scope: &WorkflowScope,
        merged: &dyn WorkflowMergedRecords,
        enrolled: &mut Enrolled,
    ) -> Result<WorkflowDecision, Denial> {
        let mut sides = WorkflowSides {
            target_changed: false,
            source_changed: false,
            converged: true,
            displaced: false,
            stale: false,
        };
        let Some(first) = scope.instances.first().copied() else {
            return Ok(WorkflowDecision::Keep);
        };
        for instance in &scope.instances {
            let one = self.instance_sides(*instance)?;
            sides.target_changed |= one.target_changed;
            sides.source_changed |= one.source_changed;
            sides.converged &= one.converged;
        }
        let one_sided = sides.target_changed != sides.source_changed;
        let mut displaced = None;
        let mut stale = None;
        if one_sided && !sides.converged {
            displaced = self.displaced(scope, sides.source_changed, merged, enrolled)?;
            stale = self.stale(scope, sides.source_changed, merged)?;
        }
        sides.displaced = displaced.is_some();
        sides.stale = stale.is_some();
        Ok(match decide_workflow(sides) {
            WorkflowVerdict::Keep => WorkflowDecision::Keep,
            WorkflowVerdict::Carry => match self.refusal(scope)? {
                Some((of, refusal)) => WorkflowDecision::Refused { of, refusal },
                None => WorkflowDecision::Carry,
            },
            WorkflowVerdict::Diverged => {
                let (instance, cause) =
                    displaced.unwrap_or((first, WorkflowDivergence::BothProgressed));
                WorkflowDecision::Diverged { instance, cause }
            }
            WorkflowVerdict::EvidenceStale => {
                WorkflowDecision::EvidenceStale(stale.expect("evidence was found stale"))
            }
        })
    }

    fn instance_sides(&self, instance: EntityId) -> Result<WorkflowSides, Denial> {
        self.compare(|view| {
            let instances = WorkflowInstances {
                layout: self.layout,
                view,
            };
            instances.history(instance)
        })
    }

    fn lineage_sides(&self, lineage: EntityId) -> Result<WorkflowSides, Denial> {
        self.compare(|view| definitions(self.layout, view, lineage))
    }

    fn compare<Held: PartialEq>(
        &self,
        read: impl Fn(&WorkflowView<'_>) -> Result<Held, Denial>,
    ) -> Result<WorkflowSides, Denial> {
        let (target, source) = (read(self.target)?, read(self.source)?);
        let mut sides = WorkflowSides {
            target_changed: false,
            source_changed: false,
            converged: target == source,
            displaced: false,
            stale: false,
        };
        for base in self.bases {
            let base = read(base)?;
            sides.target_changed |= base != target;
            sides.source_changed |= base != source;
        }
        Ok(sides)
    }

    /// The instance the merged records could not hold, if any.
    fn displaced(
        &self,
        scope: &WorkflowScope,
        carried: bool,
        merged: &dyn WorkflowMergedRecords,
        enrolled: &mut Enrolled,
    ) -> Result<Option<(EntityId, WorkflowDivergence)>, Denial> {
        use WorkflowDivergence as Cause;
        let layout = self.layout;
        let view = if carried { self.source } else { self.target };
        let held = WorkflowInstances { layout, view };
        let before = WorkflowInstances {
            layout,
            view: self.target,
        };
        for instance in &scope.instances {
            if !held.live(*instance)? {
                continue;
            }
            let place = (held.lineage(*instance)?, held.subject(*instance)?);
            let (Some(lineage), Some(subject)) = place else {
                return Err(Denial::RecordUnreadable);
            };
            if !merged.one_identity(subject) {
                return Ok(Some((*instance, Cause::SubjectRemapped)));
            }
            if !merged.holds(subject)? {
                return Ok(Some((*instance, Cause::SubjectRemoved)));
            }
            if !carried {
                continue;
            }
            let taken = !enrolled.insert((lineage, subject));
            if taken || (!before.live(*instance)? && self.occupied(scope, lineage, subject)?) {
                return Ok(Some((*instance, Cause::PlaceTaken)));
            }
        }
        Ok(None)
    }

    /// Whether another instance the target keeps live is about the same record.
    fn occupied(
        &self,
        scope: &WorkflowScope,
        lineage: EntityId,
        subject: EntityId,
    ) -> Result<bool, Denial> {
        let target = WorkflowInstances {
            layout: self.layout,
            view: self.target,
        };
        for other in target.live_in(lineage)? {
            if !scope.instances.contains(&other)
                && target.subject(other)? == Some(subject)
                && !self.ends(other)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether the source ended an instance since a base. The merge then carries its
    /// end to the target, or conflicts.
    fn ends(&self, instance: EntityId) -> Result<bool, Denial> {
        let layout = self.layout;
        let source = WorkflowInstances {
            layout,
            view: self.source,
        };
        if !self.source.holds(instance)? || source.live(instance)? {
            return Ok(false);
        }
        for view in self.bases {
            if (WorkflowInstances { layout, view }).live(instance)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn stale(
        &self,
        scope: &WorkflowScope,
        carried: bool,
        merged: &dyn WorkflowMergedRecords,
    ) -> Result<Option<WorkflowStaleEvidence>, Denial> {
        let (holder, other, held_on) = match carried {
            true => (self.source, self.target, WorkflowMergeSide::Source),
            false => (self.target, self.source, WorkflowMergeSide::Target),
        };
        let evidence = EvidenceMerge {
            layout: self.layout,
            holder,
            other,
            bases: self.bases,
            merged,
            held_on,
        };
        for instance in &scope.instances {
            if let Some(stale) = evidence.stale(*instance)? {
                return Ok(Some(stale));
            }
        }
        Ok(None)
    }

    /// What a workflow recorded is immutable, so no commit takes it back.
    fn refuses_revert(&self) -> Option<WorkflowRefusal> {
        match self.patch {
            Some(WorkflowPatchUse::Reverted) => Some(WorkflowRefusal::HistoryCannotRewind),
            Some(WorkflowPatchUse::Applied) | None => None,
        }
    }

    /// The instance that may not be carried, if any.
    fn refusal(
        &self,
        scope: &WorkflowScope,
    ) -> Result<Option<(EntityId, WorkflowRefusal)>, Denial> {
        let source = WorkflowInstances {
            layout: self.layout,
            view: self.source,
        };
        for instance in &scope.instances {
            if let Some(refusal) = self.refuses_revert() {
                return Ok(Some((*instance, refusal)));
            }
            if !source.live(*instance)? || !self.runs_on_target(*instance)? {
                continue;
            }
            if source.operation_unsettled(*instance)? {
                return Ok(Some((*instance, WorkflowRefusal::OperationUnsettled)));
            }
            if source.approval_unperformed(*instance)? {
                return Ok(Some((*instance, WorkflowRefusal::ApprovalUnperformed)));
            }
        }
        Ok(None)
    }

    /// Whether a carried instance would run on the target. One whose copy there runs
    /// on another branch stays history, as a fork's copy does.
    fn runs_on_target(&self, instance: EntityId) -> Result<bool, Denial> {
        if !self.target.holds(instance)? {
            return Ok(true);
        }
        let home = &self.layout.instance.branch_occurrence;
        Ok(self.target.u64(instance, home)? == Some(self.target_occurrence))
    }
}

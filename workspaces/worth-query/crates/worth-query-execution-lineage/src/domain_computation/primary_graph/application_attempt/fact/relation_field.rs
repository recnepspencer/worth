//! Exact revision and coupled support for one relation payload field.
use super::WorthQueryApplicationObservedRelation;
use worth_execution::{ExecutionRequest, MapKernelStop};
use worth_foundational::facade::{AspectFieldLocator, AspectValue, LocatorAuthority};
use worth_relational::facade::{
    identity::KindId,
    runtime::{
        RelationalBorrowedRecordReadDenial, RelationalFieldRevision, RelationalRelationMetadata,
        VisibilityProjectionView,
    },
    storage::RecordLifecycleState,
    transactions::RelationalExecutionDenialCause as Cause,
};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct RelationFieldRead {
    pub relation: String,
    pub edge: WorthQueryApplicationObservedRelation,
    pub locator: AspectFieldLocator,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelationFieldRevision {
    pub kind: KindId,
    pub edge: WorthQueryApplicationObservedRelation,
    pub locator: AspectFieldLocator,
    pub revision: Option<RelationalFieldRevision>,
}

impl RelationFieldRevision {
    pub fn observe(
        execution: &ExecutionRequest<'_, '_>,
        view: &VisibilityProjectionView,
        kind: KindId,
        edge: WorthQueryApplicationObservedRelation,
        locator: &AspectFieldLocator,
    ) -> Result<Option<Self>, Cause> {
        if edge_support(execution, view, kind, edge)? != EdgeSupport::Live {
            return Ok(None);
        }
        let authoritative = authoritative_locator(locator);
        let revision = view.relation_field_revision(execution, edge.relation_id, &authoritative)?;
        Ok(Some(Self {
            kind,
            edge,
            locator: locator.clone(),
            revision,
        }))
    }

    // The two roots share an admitted candidate. Compare the exact coordinate
    // from the post-own image onward, even if the operation replaced its support.
    pub(super) fn support_equal_between(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        after_own: &VisibilityProjectionView,
        complete: &VisibilityProjectionView,
    ) -> Result<bool, Cause> {
        let left = edge_support(execution, after_own, self.kind, self.edge)?;
        let right = edge_support(execution, complete, self.kind, self.edge)?;
        left.support_equal(right, || {
            self.live_field_equal(execution, after_own, complete)
        })
    }

    fn live_field_equal(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        left: &VisibilityProjectionView,
        right: &VisibilityProjectionView,
    ) -> Result<bool, Cause> {
        let relation = self.edge.relation_id;
        let locator = authoritative_locator(&self.locator);
        let [field] = locator.field_path().fields() else {
            return Err(Cause::ContentInconsistency);
        };
        let revision = |view: &VisibilityProjectionView| {
            view.relation_field_revision(execution, relation, &locator)?
                .ok_or(Cause::ContentInconsistency)
        };
        if revision(left)? != revision(right)? {
            return Ok(false);
        }

        // Coupled contributions can stamp different values with one version.
        let aspect = locator.aspect().aspect_key();
        left.read_relation_aspect_field(execution, relation, aspect, field, |before| {
            right
                .read_relation_aspect_field(execution, relation, aspect, field, |after| {
                    equal_value(execution, before, after)
                })
                .map_err(read_cause)?
                .ok_or(Cause::ContentInconsistency)?
        })
        .map_err(read_cause)?
        .ok_or(Cause::ContentInconsistency)?
    }

    pub fn remains_equal(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        view: &VisibilityProjectionView,
    ) -> Result<bool, Cause> {
        Ok(
            Self::observe(execution, view, self.kind, self.edge, &self.locator)?.as_ref()
                == Some(self),
        )
    }

    pub fn write_locator(&self, output: &mut dyn std::fmt::Write) -> std::fmt::Result {
        let id = self.edge.relation_id;
        let [field] = self.locator.field_path().fields() else {
            return Err(std::fmt::Error);
        };
        let aspect = self.locator.aspect().aspect_key().as_str();
        let field = field.as_str();
        write!(
            output,
            "application-relation-field:{}:{}:{}:{}:{aspect}{field}",
            id.partition_value(),
            id.local_slot_value(),
            id.generation_value(),
            aspect.len(),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EdgeSupport {
    Absent,
    Live,
    Different,
}

impl EdgeSupport {
    fn support_equal(
        self,
        other: Self,
        compare_live: impl FnOnce() -> Result<bool, Cause>,
    ) -> Result<bool, Cause> {
        match (self, other) {
            (Self::Absent, Self::Absent) => Ok(true),
            (Self::Live, Self::Live) => compare_live(),
            _ => Ok(false),
        }
    }
}

fn edge_support(
    execution: &ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    kind: KindId,
    edge: WorthQueryApplicationObservedRelation,
) -> Result<EdgeSupport, Cause> {
    let work = view
        .exact_relation_metadata_read_work_bound()
        .ok_or(Cause::ContentInconsistency)?;
    let (record, _) = execution
        .run_native_with_checkpoint(|control| {
            if control.has_accounting() {
                control.checkpoint(work)?;
            } else {
                control.poll()?;
            }
            Ok::<_, MapKernelStop>(view.read_exact_relation_metadata(execution, edge.relation_id))
        })
        .map_err(Cause::from)?;
    let record = record.map_err(Cause::from)?.map_err(read_cause)?;
    Ok(match record {
        None => EdgeSupport::Absent,
        Some(RelationalRelationMetadata {
            relation_id,
            kind_id,
            lifecycle: RecordLifecycleState::Live,
            source,
            target,
        }) if relation_id == edge.relation_id
            && kind_id == kind
            && source == edge.from
            && target == edge.to =>
        {
            EdgeSupport::Live
        }
        Some(_) => EdgeSupport::Different,
    })
}

fn authoritative_locator(locator: &AspectFieldLocator) -> AspectFieldLocator {
    AspectFieldLocator::new(
        LocatorAuthority::Authoritative,
        locator.aspect().aspect_key().clone(),
        locator.field_path().clone(),
    )
}

fn read_cause(denial: RelationalBorrowedRecordReadDenial) -> Cause {
    match denial {
        RelationalBorrowedRecordReadDenial::Execution(cause) => cause,
        RelationalBorrowedRecordReadDenial::ExactBasisRequired => Cause::ContentInconsistency,
    }
}

fn equal_value(
    execution: &ExecutionRequest<'_, '_>,
    left: Option<&AspectValue>,
    right: Option<&AspectValue>,
) -> Result<bool, Cause> {
    let work = left
        .map_or(1, AspectValue::semantic_byte_width)
        .checked_add(right.map_or(1, AspectValue::semantic_byte_width))
        .ok_or(Cause::WorkCounterOverflow)?;
    let (equal, _) = execution
        .run_native_with_checkpoint(|control| {
            if control.has_accounting() {
                control.checkpoint(work as u64)?;
            } else {
                control.poll()?;
            }
            Ok::<_, MapKernelStop>(left == right)
        })
        .map_err(Cause::from)?;
    equal.map_err(Cause::from)
}

#[cfg(test)]
mod tests {
    use super::EdgeSupport::{Absent, Different, Live};

    #[test]
    fn an_edge_absent_after_its_own_effect_can_stay_absent() {
        assert!(Absent
            .support_equal(Absent, || panic!("no live field to compare"))
            .unwrap());
    }

    #[test]
    fn a_live_edge_after_its_own_effect_requires_matching_field_support() {
        assert!(Live.support_equal(Live, || Ok(true)).unwrap());
        assert!(!Live.support_equal(Live, || Ok(false)).unwrap());
    }

    #[test]
    fn a_later_edge_removal_or_replacement_changes_support() {
        for (after_own, complete) in [
            (Live, Absent),
            (Absent, Live),
            (Live, Different),
            (Different, Different),
        ] {
            assert!(!after_own
                .support_equal(complete, || panic!("no matching live edges"))
                .unwrap());
        }
    }
}

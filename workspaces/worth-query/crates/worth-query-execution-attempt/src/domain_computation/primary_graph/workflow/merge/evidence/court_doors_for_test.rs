//! Sealed test doors over this module's private members.
use super::*;
use worth_foundational::facade::AspectKey;

/// One fact some evidence read, as it was when it was collected.
pub struct CollectedReadForTest(EvidenceRead);

impl CollectedReadForTest {
    /// That the record has the aspect.
    #[doc(hidden)]
    pub fn aspect_present(
        entity: EntityId,
        aspect: AspectKey,
        collected: &WorkflowView<'_>,
    ) -> Result<Self, Denial> {
        Self::at(entity, ReadOf::Aspect(aspect, Some(true)), collected)
    }

    /// That the record does not have the aspect.
    #[doc(hidden)]
    pub fn aspect_absent(
        entity: EntityId,
        aspect: AspectKey,
        collected: &WorkflowView<'_>,
    ) -> Result<Self, Denial> {
        Self::at(entity, ReadOf::Aspect(aspect, Some(false)), collected)
    }

    #[doc(hidden)]
    pub fn field(
        entity: EntityId,
        locator: AspectFieldLocator,
        collected: &WorkflowView<'_>,
    ) -> Result<Self, Denial> {
        Self::at(entity, ReadOf::Field(locator), collected)
    }

    fn at(entity: EntityId, of: ReadOf, collected: &WorkflowView<'_>) -> Result<Self, Denial> {
        let mut read = EvidenceRead {
            entity,
            stamp: 0,
            of,
        };
        read.stamp = read.revision(collected)?;
        Ok(Self(read))
    }

    /// Why it does not stand after a merge, if it does not.
    #[doc(hidden)]
    pub fn stale<'a>(
        &self,
        layout: &WorthQueryWorkflowLayout,
        (holder, other): (&WorkflowView<'a>, &WorkflowView<'a>),
        bases: &[WorkflowView<'a>],
        merged: &dyn WorkflowMergedRecords,
        held_on: WorkflowMergeSide,
    ) -> Result<Option<WorkflowEvidenceCause>, Denial> {
        let merge = EvidenceMerge {
            layout,
            holder,
            other,
            bases,
            merged,
            held_on,
        };
        merge.read_stale(&self.0, false)
    }
}

//! Producer attribution for touches, including records shared with emergency review.
use std::collections::BTreeSet;

use worth_relational::facade::{
    history::CommitId, mvcc::RequiredOutputPublicationMeaning as Produced,
    publication::CommitSpanRead, transactions::RecordRef,
};

use super::{Denial, DerivedTouches, TouchedRecord, TouchedRecords, WorthQueryPrimaryGraphLayout};

/// A producer's original request receipt remains with the branch that ran it.
/// Any other unclaimed creation could carry application state into a merge.
pub(super) fn has_unclaimed_application_writes(
    read: &CommitSpanRead<'_>,
    layout: &WorthQueryPrimaryGraphLayout,
) -> bool {
    if read.unclaimed_edit_creations.is_empty() {
        return false;
    }
    use worth_relational::facade::history::RelationalDescriptiveTouch;
    let receipt_kind = layout.provider_idempotency().entity_kind;
    let receipts: BTreeSet<_> = read
        .touches
        .iter()
        .filter_map(|touch| match touch {
            RelationalDescriptiveTouch::EntityLifecycle { entity, kind }
                if *kind == receipt_kind =>
            {
                Some(RecordRef::Entity(*entity))
            }
            _ => None,
        })
        .collect();
    read.unclaimed_edit_creations
        .iter()
        .any(|record| !receipts.contains(record))
}

pub(super) enum TouchOrigin<P> {
    Authored,
    Coupled(P),
    Uncoupled(Option<P>),
}

impl<'a> TouchOrigin<&'a Produced> {
    pub(super) fn of(read: &CommitSpanRead<'a>, record: &RecordRef) -> Self {
        if read.partitions_output_touches {
            read.derived_origins
                .iter()
                .find(|(id, _)| id == record)
                .map_or(Self::Authored, |(_, meaning)| Self::Coupled(*meaning))
        } else {
            Self::uncoupled(read)
        }
    }

    pub(super) fn uncoupled(read: &CommitSpanRead<'a>) -> Self {
        if read.publishes_derived_output {
            Self::Uncoupled(read.produced)
        } else {
            Self::Authored
        }
    }

    fn owned(self) -> TouchOrigin<Produced> {
        match self {
            Self::Authored => TouchOrigin::Authored,
            Self::Coupled(meaning) => TouchOrigin::Coupled(meaning.clone()),
            Self::Uncoupled(meaning) => TouchOrigin::Uncoupled(meaning.cloned()),
        }
    }

    pub(super) fn route(
        self,
        derived: DerivedTouches<'_>,
        whole: bool,
        emergency: bool,
    ) -> TouchRoute<'a> {
        match self {
            Self::Authored => TouchRoute::Authored,
            Self::Coupled(meaning) | Self::Uncoupled(Some(meaning))
                if whole && !emergency && derived.sets_aside(Some(meaning)) =>
            {
                TouchRoute::SetAside(meaning)
            }
            Self::Coupled(meaning) if whole && !emergency => TouchRoute::Dependent(meaning),
            Self::Uncoupled(Some(meaning)) => TouchRoute::AuthoredAndDependent(meaning),
            Self::Coupled(_) | Self::Uncoupled(None) => TouchRoute::Unadmitted,
        }
    }
}

/// A shared record can have a different origin in each commit in the span.
#[derive(Default)]
pub(super) struct SharedOrigins(Vec<(CommitId, TouchOrigin<Produced>)>);

impl SharedOrigins {
    pub(super) fn note(&mut self, commit: CommitId, origin: TouchOrigin<&Produced>) {
        // All touches of a record in one commit have the same origin.
        if !self.0.last().is_some_and(|(last, _)| *last == commit) {
            self.0.push((commit, origin.owned()));
        }
    }

    pub(super) fn routes(
        &self,
        derived: DerivedTouches<'_>,
        whole: bool,
        emergency: bool,
    ) -> impl Iterator<Item = TouchRoute<'_>> {
        self.0.iter().map(move |(_, origin)| {
            let origin = match origin {
                TouchOrigin::Authored => TouchOrigin::Authored,
                // Shared output crossing the emergency surface stays fail-closed.
                _ if emergency || !whole => return TouchRoute::Unadmitted,
                TouchOrigin::Coupled(meaning) => TouchOrigin::Coupled(meaning),
                TouchOrigin::Uncoupled(meaning) => TouchOrigin::Uncoupled(meaning.as_ref()),
            };
            origin.route(derived, whole, emergency)
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum TouchRoute<'a> {
    Authored,
    SetAside(&'a Produced),
    Dependent(&'a Produced),
    AuthoredAndDependent(&'a Produced),
    Unadmitted,
}

/// Accumulates the same classifications for immediate and deferred touches.
#[derive(Default)]
pub(super) struct TouchesByOrigin {
    pub(super) touched: TouchedRecords,
    unadmitted: TouchedRecords,
    dependent: TouchedRecords,
    families: BTreeSet<String>,
}

impl TouchesByOrigin {
    pub(super) fn note(
        &mut self,
        layout: &WorthQueryPrimaryGraphLayout,
        record: TouchedRecord,
        visible: bool,
        emergency: bool,
        route: TouchRoute<'_>,
    ) -> Result<(), Denial> {
        match route {
            TouchRoute::SetAside(meaning) => self.touched.set_aside(layout, record, meaning),
            TouchRoute::Dependent(meaning) => {
                self.families.insert(meaning.family.clone());
                self.dependent.note(layout, record, visible, emergency)
            }
            TouchRoute::Authored => self.touched.note(layout, record, visible, emergency),
            TouchRoute::AuthoredAndDependent(meaning) => {
                self.touched.note(layout, record, visible, emergency)?;
                self.families.insert(meaning.family.clone());
                self.dependent.note(layout, record, visible, emergency)
            }
            TouchRoute::Unadmitted => {
                self.touched.note(layout, record, visible, emergency)?;
                self.unadmitted.note(layout, record, visible, emergency)
            }
        }
    }

    pub(super) fn denial(&self, derived: DerivedTouches<'_>) -> Option<Denial> {
        if self.unadmitted.touches_application() {
            Some(Denial::DerivedOutputMergeNotYetAdmitted)
        } else if self.dependent.touches_application() {
            Some(derived.refusal(self.families.first()))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::derived_touches::FreshFamilies;
    use super::*;
    use worth_foundational_identities::facade::CanonicalDigestId;
    use worth_relational::facade::identity::{EntityId, PartitionId};

    #[test]
    fn shared_coupled_output_keeps_its_origin_through_emergency_classification() {
        let partition = PartitionId::new(1);
        let authored = EntityId::new(partition, 1, 0);
        let output = EntityId::new(partition, 2, 0);
        let meaning = worth_relational::facade::mvcc::RequiredOutputPublicationMeaning {
            implementation: worth_relational::facade::mvcc::RequiredOutputProducingImplementation::from_checkpoint([1; 16], [2; 32]).unwrap(),
            family: "measure".into(),
            source_scope: authored,
            source_partition: CanonicalDigestId::new([3; 32]),
            source_epoch: CanonicalDigestId::new([4; 32]),
        };
        let output = RecordRef::Entity(output);
        let authored = RecordRef::Entity(authored);
        let mut read = CommitSpanRead {
            commit: CommitId(1),
            touches: &[],
            index_row_touches: Some(&[]),
            publishes_derived_output: true,
            partitions_output_touches: true,
            produced: None,
            derived_records: &[output.clone()],
            derived_origins: &[(output.clone(), &meaning)],
            unclaimed_edit_creations: &[],
        };

        let mut derived_record = SharedOrigins::default();
        derived_record.note(read.commit, TouchOrigin::of(&read, &output));
        let mut authored_record = SharedOrigins::default();
        authored_record.note(read.commit, TouchOrigin::of(&read, &authored));
        let fresh = FreshFamilies::measure_fixture();
        let mode = DerivedTouches::SetAside(&fresh);
        assert_eq!(
            derived_record.routes(mode, true, false).collect::<Vec<_>>(),
            [TouchRoute::SetAside(&meaning)]
        );
        assert_eq!(
            authored_record
                .routes(mode, true, false)
                .collect::<Vec<_>>(),
            [TouchRoute::Authored]
        );
        assert_eq!(
            derived_record.routes(mode, true, true).collect::<Vec<_>>(),
            [TouchRoute::Unadmitted]
        );
        assert_eq!(
            derived_record
                .routes(DerivedTouches::Refused, true, false)
                .collect::<Vec<_>>(),
            [TouchRoute::Dependent(&meaning)]
        );

        read.commit = CommitId(2);
        read.partitions_output_touches = false;
        derived_record.note(read.commit, TouchOrigin::of(&read, &output));
        assert_eq!(
            derived_record.routes(mode, true, false).collect::<Vec<_>>(),
            [TouchRoute::SetAside(&meaning), TouchRoute::Unadmitted]
        );
    }
}

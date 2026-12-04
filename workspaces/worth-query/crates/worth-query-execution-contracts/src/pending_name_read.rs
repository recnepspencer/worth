use worth_relational::facade::lineage::{LineageRecordTarget, PersistentNameSubjectKind};
use worth_relational::facade::runtime::{CustomInvariantNameView, CustomInvariantRecordName};

/// One answer a decision read from an envelope's pending names, retained
/// with the coupled assembly until the envelope completes.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PendingNameRead {
    /// `record` carried the name whose digest is `name`.
    Name {
        record: LineageRecordTarget,
        name: [u8; 32],
    },
    /// A birth of a `subject` name with digest `name` was recorded.
    Birth {
        subject: PersistentNameSubjectKind,
        name: [u8; 32],
    },
}

impl PendingNameRead {
    /// Whether an envelope's proposed `names` still give this answer: the
    /// record still carries exactly that name, or that birth is still
    /// recorded (a birth's digest fixes its parts).
    ///
    /// Complexity: O(log r) in the envelope's r named records and births.
    pub fn holds(&self, names: &dyn CustomInvariantNameView) -> bool {
        match *self {
            Self::Name { record, name } => matches!(
                names.record_name(record),
                CustomInvariantRecordName::Named(key) if *key.digest() == name
            ),
            Self::Birth { subject, name } => names.recorded_name(subject, &name).is_some(),
        }
    }
}

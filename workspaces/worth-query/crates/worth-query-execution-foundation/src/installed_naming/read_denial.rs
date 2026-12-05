//! Typed refusals of a tracked persistent-name read.

use std::fmt;

use worth_query_declaration::facade::application_naming::DiscriminatorScanError;
use worth_relational::facade::lineage::{
    LineageRecordTarget, PersistentNameSubjectKind, RelationalPersistentNameReadDenial,
};

/// Why a tracked name read refused, apart from resolution's own outcomes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExecutionNameReadDenial {
    /// Relational refused the read at the reader's observation.
    Relational(RelationalPersistentNameReadDenial),
    /// No persistent name was bound to the record at the reader's basis.
    RecordNotNamed { record: LineageRecordTarget },
    /// The record's name no longer designates it at the reader's basis: the
    /// record was retired, replaced, split or merged away. Resolve the held
    /// name instead.
    RecordNoLongerNamed { record: LineageRecordTarget },
    /// The record is not one the batch read observed.
    RecordNotObserved { record: LineageRecordTarget },
    /// The name was born under a scheme the runtime has not installed.
    UnknownScheme { scheme_id: Option<String> },
    /// The name belongs to another subject class than the one requested.
    SubjectKindMismatch {
        expected: PersistentNameSubjectKind,
        actual: PersistentNameSubjectKind,
    },
    /// The name's installed scheme governs another declared subject than the
    /// requested kind `K`.
    KindIdentityMismatch {
        scheme_id: String,
        expected_subject: String,
        requested_subject: String,
    },
    /// The held name has no birth recorded and visible at the reader's
    /// basis: it is born later, on another branch, or never.
    UnknownName,
    /// A recorded birth carries malformed discriminator bytes.
    MalformedDiscriminator(DiscriminatorScanError),
    /// A recorded birth's parent is not recorded at the reader's basis.
    UnrecordedBirthReference { digest: [u8; 32] },
    /// A birth looked up by its parts references a name only its own
    /// commit mints; only committed references can match a recorded birth.
    SameCommitBirthReference,
    /// A carrier or side filter lowered to an empty payload; the typed
    /// [`NameSelection`](worth_query_declaration::facade::application_naming::NameSelection)
    /// constructors never build one.
    EmptySelectionFilter,
}

impl fmt::Display for ExecutionNameReadDenial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Relational(denial) => write!(formatter, "relational name read refused: {denial:?}"),
            Self::RecordNotNamed { record } => {
                write!(formatter, "record {record:?} carries no persistent name at this basis")
            }
            Self::RecordNoLongerNamed { record } => write!(
                formatter,
                "record {record:?} is no longer designated by its persistent name at this basis"
            ),
            Self::RecordNotObserved { record } => {
                write!(formatter, "record {record:?} was not observed by this name read")
            }
            Self::UnknownScheme { scheme_id } => {
                write!(formatter, "persistent name scheme {scheme_id:?} is not installed")
            }
            Self::SubjectKindMismatch { expected, actual } => write!(
                formatter,
                "persistent name read expected subject {expected:?}, found {actual:?}"
            ),
            Self::KindIdentityMismatch {
                scheme_id,
                expected_subject,
                requested_subject,
            } => write!(
                formatter,
                "name under scheme `{scheme_id}` belongs to subject `{expected_subject}`, not `{requested_subject}`"
            ),
            Self::UnknownName => {
                formatter.write_str("no birth of this name is recorded at this basis")
            }
            Self::MalformedDiscriminator(error) => error.fmt(formatter),
            Self::UnrecordedBirthReference { .. } => {
                formatter.write_str("a recorded birth's parent is not recorded at this basis")
            }
            Self::SameCommitBirthReference => {
                formatter.write_str("a birth lookup cannot reference a same-commit name")
            }
            Self::EmptySelectionFilter => formatter.write_str("selection filter is empty"),
        }
    }
}

impl std::error::Error for ExecutionNameReadDenial {}

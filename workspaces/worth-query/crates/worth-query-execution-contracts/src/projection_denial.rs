use worth_query_execution_foundation::facade::primary_graph::value_decode::WorthQueryValueDecodeDenial;

/// Why a query result row could not be projected into an application value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationProjectionDenialKind {
    /// Native admitted value decoding refused the original execution request.
    ValueDecode(WorthQueryValueDecodeDenial),
    /// The selected field is not part of this row's projection.
    FieldNotProjected,
    /// The field selector does not match the installed field contract or disclosure.
    FieldContractMismatch,
    /// The field's value could not be decoded as the selector's value type.
    FieldTypeMismatch,
    /// A required field was withheld by governed disclosure.
    FieldOmitted,
    /// The selected relation is not part of this row's projection.
    RelationNotProjected,
    /// The relation selector does not match the installed relation contract or
    /// disclosure.
    RelationContractMismatch,
    /// The relation's result count does not match the selector's cardinality.
    RelationCardinalityMismatch,
    /// A required relation was withheld by governed disclosure.
    RelationOmitted,
    /// A one-of slot's record has no case where one is required, or several.
    CorruptOneOf,
    /// Persistent names were not read for this projection: the read lane does
    /// not project names, or the name index refused at the read's basis.
    PersistentNamesUnavailable,
    /// The row's record carries no persistent name a required name slot
    /// could project.
    PersistentNameMissing,
    /// The row's record is named as another kind than the name slot's.
    PersistentNameKindMismatch,
    /// Application projection code rejected the row with `reject`.
    DomainProjectionRejected,
}

/// Refusal to project a query result row into an application value.
///
/// Returned by row reads and by application code through `reject`.
/// [`Self::kind`] says why and the subject names the refused result path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationProjectionDenial {
    kind: WorthQueryApplicationProjectionDenialKind,
    subject: String,
}

impl WorthQueryApplicationProjectionDenial {
    pub fn reject(subject: impl Into<String>) -> Self {
        Self::new(
            WorthQueryApplicationProjectionDenialKind::DomainProjectionRejected,
            subject,
        )
    }

    pub const fn kind(&self) -> WorthQueryApplicationProjectionDenialKind {
        self.kind
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub fn new(
        kind: WorthQueryApplicationProjectionDenialKind,
        subject: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            subject: subject.into(),
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryApplicationProjectionDenialKind, denial => {
    use worth_query_admission::query_denial_description as describe;
    use worth_execution::report::Disposition;
    let (class, disposition) = match denial {
        Self::ValueDecode(cause) => return describe!("query.result_projection", from cause, "Application query result projection was refused."),
        Self::FieldOmitted | Self::RelationOmitted | Self::DomainProjectionRejected => (worth_execution::report::DenialClass::Authorization, Disposition::Reauthorize),
        Self::PersistentNamesUnavailable => (worth_execution::report::DenialClass::Unavailable, Disposition::Final),
        Self::PersistentNameMissing => (worth_execution::report::DenialClass::NotFound, Disposition::Final),
        Self::CorruptOneOf | Self::FieldNotProjected | Self::FieldContractMismatch | Self::FieldTypeMismatch | Self::RelationNotProjected | Self::RelationContractMismatch | Self::RelationCardinalityMismatch | Self::PersistentNameKindMismatch => (worth_execution::report::DenialClass::Defect, Disposition::Escalate),
    };
    worth_query_admission::integration::denial_report::DenialDescription::new(
        describe!(@code "query.result_projection"), class, "Application query result projection was refused.",
    ).with_disposition(disposition)
}; denial => match denial {
    Self::ValueDecode(cause) => Some(cause),
    _ => None,
});

worth_query_admission::query_denial_report!(WorthQueryApplicationProjectionDenial, forwarding kind);

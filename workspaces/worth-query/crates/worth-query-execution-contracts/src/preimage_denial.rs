//! Pre-image retention denial and relation pre-image failure vocabulary.

use worth_relational::facade::transactions::RecordRef;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryPreImageRetentionDenial {
    Content(worth_relational::facade::content::RelationalContentDenial),
    MissingDemandedField,
    ExceedsByteBound,
    EmptyDemand,
    /// Demanded loci have no unique common mutated record, or a demanded locus
    /// has several admitted observations on that selected record (Q8.26-C7).
    AmbiguousDemandedField,
    /// The operation mutates nothing, so there is no prior truth to invert.
    NoMutatedRecord,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryRelationPreImageDenial {
    MissingObservation,
    MissingMutation,
    ExceedsByteBound,
    UnsupportedVisibility,
    IncompleteInverse,
    ForeignEndpoint,
    ExtraInverse,
    RepeatedInverse,
    RestoredFieldMismatch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryRelationPreImageFailure {
    kind: WorthQueryRelationPreImageDenial,
    affected_records: Vec<RecordRef>,
}

impl WorthQueryRelationPreImageFailure {
    pub fn kind(&self) -> WorthQueryRelationPreImageDenial {
        self.kind
    }

    pub fn affected_records(&self) -> &[RecordRef] {
        &self.affected_records
    }

    pub fn new(kind: WorthQueryRelationPreImageDenial, affected_records: Vec<RecordRef>) -> Self {
        Self {
            kind,
            affected_records,
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryPreImageRetentionDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Content(..) => description!(
            "query.contracts.preimage_retention.content",
            InvalidInput,
            "Preimage retention: content.",
        ),
        Self::MissingDemandedField => description!(
            "query.contracts.preimage_retention.missing_demanded_field",
            NotFound,
            "Preimage retention: missing demanded field.",
        ),
        Self::ExceedsByteBound => description!(
            "query.contracts.preimage_retention.exceeds_byte_bound",
            Exhausted,
            "Preimage retention: exceeds byte bound.",
        ),
        Self::EmptyDemand => description!(
            "query.contracts.preimage_retention.empty_demand",
            InvalidInput,
            "Preimage retention: empty demand.",
        ),
        Self::AmbiguousDemandedField => description!(
            "query.contracts.preimage_retention.ambiguous_demanded_field",
            InvalidInput,
            "Preimage retention: ambiguous demanded field.",
        ),
        Self::NoMutatedRecord => description!(
            "query.contracts.preimage_retention.no_mutated_record",
            InvalidInput,
            "Preimage retention: no mutated record.",
        ),
    }
});

impl std::error::Error for WorthQueryPreImageRetentionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Content(cause) => Some(cause),
            Self::MissingDemandedField
            | Self::ExceedsByteBound
            | Self::EmptyDemand
            | Self::AmbiguousDemandedField
            | Self::NoMutatedRecord => None,
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryRelationPreImageDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::MissingObservation => description!(
            "query.contracts.relation_preimage.missing_observation",
            NotFound,
            "Relation preimage: missing observation.",
        ),
        Self::MissingMutation => description!(
            "query.contracts.relation_preimage.missing_mutation",
            NotFound,
            "Relation preimage: missing mutation.",
        ),
        Self::ExceedsByteBound => description!(
            "query.contracts.relation_preimage.exceeds_byte_bound",
            Exhausted,
            "Relation preimage: exceeds byte bound.",
        ),
        Self::UnsupportedVisibility => description!(
            "query.contracts.relation_preimage.unsupported_visibility",
            InvalidInput,
            "Relation preimage: unsupported visibility.",
        ),
        Self::IncompleteInverse => description!(
            "query.contracts.relation_preimage.incomplete_inverse",
            Invariant,
            "Relation preimage: incomplete inverse.",
        ),
        Self::ForeignEndpoint => description!(
            "query.contracts.relation_preimage.foreign_endpoint",
            Conflict,
            "Relation preimage: foreign endpoint.",
        ),
        Self::ExtraInverse => description!(
            "query.contracts.relation_preimage.extra_inverse",
            InvalidInput,
            "Relation preimage: extra inverse.",
        ),
        Self::RepeatedInverse => description!(
            "query.contracts.relation_preimage.repeated_inverse",
            InvalidInput,
            "Relation preimage: repeated inverse.",
        ),
        Self::RestoredFieldMismatch => description!(
            "query.contracts.relation_preimage.restored_field_mismatch",
            Conflict,
            "Relation preimage: restored field mismatch.",
        ),
    }
});

impl std::error::Error for WorthQueryRelationPreImageDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

worth_query_admission::query_denial_report!(WorthQueryRelationPreImageFailure, denial => worth_query_admission::query_denial_description!("query.contracts.relation_preimage", from &denial.kind, "Relation preimage failed."));

impl std::error::Error for WorthQueryRelationPreImageFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.kind)
    }
}

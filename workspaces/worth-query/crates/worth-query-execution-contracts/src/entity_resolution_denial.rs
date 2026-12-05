/// Why an entity could not be resolved from its identity field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryEntityResolutionDenialKind {
    Stopped(worth_relational::facade::transactions::RelationalExecutionDenialCause),
    Refused(WorthQueryEntityResolutionRefusalKind),
}

/// An ordinary resolution refusal from installed identity fields and exact truth.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryEntityResolutionRefusalKind {
    /// The supplied phase belongs to another installed runtime.
    ForeignPhase,
    /// The primary graph is not installed.
    PrimaryGraphNotInstalled,
    /// The identity field is not installed.
    FieldNotInstalled,
    /// The identity value could not be encoded.
    ValueEncodingRejected,
    /// The identity index is unavailable.
    EqualityIndexUnavailable,
    /// No entity has this identity.
    UnknownEntity,
    /// More than one entity has this identity.
    AmbiguousEntity,
    /// The identity index disagrees with stored records.
    CorruptIdentityIndex,
    /// A complete selection needs a nonzero finite candidate limit.
    InvalidCandidateLimit,
    /// The complete equality result exceeds the caller's candidate limit.
    CandidateLimitExceeded { maximum: usize },
    /// The installed limit on concurrently active snapshots was reached.
    ActiveSnapshotCapacityExhausted { maximum_active_snapshots: usize },
    /// The runtime ran out of snapshot identities.
    SnapshotIdentityExhausted,
    /// No capacity remains to retain a basis.
    RetentionCapacityExhausted,
    /// The runtime ran out of basis-retention identities.
    RetentionIdentityExhausted,
    /// The identity or snapshot belongs to a different runtime or binding.
    ForeignResolutionTruth,
}

/// Refusal to resolve an entity from its identity field.
///
/// Nothing was read beyond the lookup. [`Self::kind`] says why and
/// [`Self::subject`] names the entity or field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryEntityResolutionDenial {
    kind: WorthQueryEntityResolutionDenialKind,
    subject: String,
    native_lookup: Option<Box<NativeLookup>>,
    keyed: Option<Box<crate::keyed_entity_refusal::WorthQueryKeyedEntityRefusal>>,
}

type NativeLookup = (
    worth_relational::facade::indexes::DerivedIndexId,
    worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind,
);

impl WorthQueryEntityResolutionDenial {
    pub fn new(kind: WorthQueryEntityResolutionDenialKind, subject: impl Into<String>) -> Self {
        Self {
            kind,
            subject: subject.into(),
            native_lookup: None,
            keyed: None,
        }
    }

    /// Names the entity type and key an `UnknownEntity` refusal looked for.
    pub fn with_keyed_entity(
        mut self,
        keyed: crate::keyed_entity_refusal::WorthQueryKeyedEntityRefusal,
    ) -> Self {
        self.keyed = Some(Box::new(keyed));
        self
    }

    /// The entity type and key this refusal names, when the resolver knew them.
    pub fn keyed_entity(
        &self,
    ) -> Option<&crate::keyed_entity_refusal::WorthQueryKeyedEntityRefusal> {
        self.keyed.as_deref()
    }

    pub fn with_native_lookup(
        mut self,
        index: worth_relational::facade::indexes::DerivedIndexId,
        cause: worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind,
    ) -> Self {
        self.native_lookup = Some(Box::new((index, cause)));
        self
    }
    /// The original exact index failure, when Native refused the identity lookup.
    pub const fn native_lookup(
        &self,
    ) -> Option<(
        worth_relational::facade::indexes::DerivedIndexId,
        worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind,
    )> {
        match &self.native_lookup {
            Some(lookup) => Some(**lookup),
            None => None,
        }
    }

    pub const fn kind(&self) -> WorthQueryEntityResolutionDenialKind {
        self.kind
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }
}

impl worth_execution::ChargedBytes for WorthQueryEntityResolutionDenial {
    fn additional_charged_bytes(&self) -> u64 {
        let keyed = self.keyed.as_deref().map_or(0, |keyed| {
            std::mem::size_of_val(keyed) + keyed.entity().len() + keyed.field().len()
        });
        let native_lookup = self
            .native_lookup
            .as_deref()
            .map_or(0, std::mem::size_of_val);
        (self.subject.capacity() + keyed + native_lookup) as u64
    }
}

worth_query_admission::query_denial_report!(WorthQueryEntityResolutionDenial, denial => {
    use WorthQueryEntityResolutionDenialKind::{Refused, Stopped};
    use WorthQueryEntityResolutionRefusalKind as Refusal;
    use worth_query_admission::query_denial_description as describe;
    match &denial.kind {
        Stopped(cause) => crate::relational_execution_denial::relational_execution_report(
            *cause,
            describe!(@code "query.contracts.entity_resolution"),
            "Entity resolution stopped during execution.",
        ),
        Refused(kind) => match kind {
            Refusal::UnknownEntity =>
                describe!("query.contracts.entity_resolution", NotFound, "No entity has this identity."),
            Refusal::PrimaryGraphNotInstalled | Refusal::FieldNotInstalled =>
                describe!("query.contracts.entity_resolution", NotFound, "The graph or identity field is not installed."),
            Refusal::CorruptIdentityIndex =>
                describe!("query.contracts.entity_resolution", Defect, "The entity identity index is inconsistent."),
            Refusal::EqualityIndexUnavailable =>
                describe!("query.contracts.entity_resolution", Unavailable, "The entity identity index is unavailable."),
            Refusal::CandidateLimitExceeded { .. }
            | Refusal::ActiveSnapshotCapacityExhausted { .. }
            | Refusal::SnapshotIdentityExhausted
            | Refusal::RetentionCapacityExhausted
            | Refusal::RetentionIdentityExhausted =>
                describe!("query.contracts.entity_resolution", Exhausted, "Entity resolution exceeded an execution limit."),
            Refusal::ForeignPhase | Refusal::ForeignResolutionTruth | Refusal::AmbiguousEntity =>
                describe!("query.contracts.entity_resolution", Conflict, "Entity resolution has conflicting identity or authority."),
            Refusal::InvalidCandidateLimit | Refusal::ValueEncodingRejected =>
                describe!("query.contracts.entity_resolution", InvalidInput, "Entity resolution received invalid input."),
        },
    }
});

impl std::error::Error for WorthQueryEntityResolutionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            WorthQueryEntityResolutionDenialKind::Stopped(cause) => Some(cause),
            WorthQueryEntityResolutionDenialKind::Refused(_) => self
                .keyed
                .as_deref()
                .map(|cause| cause as &dyn std::error::Error),
        }
    }
}

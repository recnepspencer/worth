//! A keyed lookup that found nothing, or a keyed write whose key another
//! entity already holds, preserved as typed evidence through handler execution.
use worth_foundational::facade::AspectValue;

mod field_label;

/// What a keyed lookup or keyed write found.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum WorthQueryKeyedEntityOutcome {
    /// No entity holds the key.
    NotFound,
    /// Another entity already holds the key, or the write names it twice.
    AlreadyExists,
}

/// Which entity and key a keyed refusal names.
///
/// Carried by the denial that refused the request, so an application branches
/// on [`Self::outcome`] and reports [`Self::entity`], [`Self::field`] and
/// [`Self::key`] instead of parsing a diagnostic subject.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryKeyedEntityRefusal {
    outcome: WorthQueryKeyedEntityOutcome,
    entity: String,
    field: String,
    key: Option<AspectValue>,
}

impl WorthQueryKeyedEntityRefusal {
    /// No `entity` holds `key` in its identity `field`.
    pub fn not_found(
        entity: impl Into<String>,
        field: impl Into<String>,
        key: Option<AspectValue>,
    ) -> Self {
        Self::new(WorthQueryKeyedEntityOutcome::NotFound, entity, field, key)
    }

    /// Another `entity` already holds `key` in its unique `field`.
    pub fn already_exists(
        entity: impl Into<String>,
        field: impl Into<String>,
        key: Option<AspectValue>,
    ) -> Self {
        Self::new(
            WorthQueryKeyedEntityOutcome::AlreadyExists,
            entity,
            field,
            key,
        )
    }

    fn new(
        outcome: WorthQueryKeyedEntityOutcome,
        entity: impl Into<String>,
        field: impl Into<String>,
        key: Option<AspectValue>,
    ) -> Self {
        Self {
            outcome,
            entity: entity.into(),
            field: field.into(),
            key,
        }
    }

    pub const fn outcome(&self) -> WorthQueryKeyedEntityOutcome {
        self.outcome
    }

    /// The declared entity type name.
    pub fn entity(&self) -> &str {
        &self.entity
    }

    /// The declared identity or unique field name.
    pub fn field(&self) -> &str {
        &self.field
    }

    /// The keyed field as lowercase words naming its entity exactly once, for
    /// messages: `Order` / `OrderOrderId` and `Order` / `OrderId` both read
    /// `order id`, `Item` / `Sku` reads `item sku`. [`Self::field`] stays the
    /// declared name.
    pub fn field_label(&self) -> String {
        field_label::qualified_field_label(&self.entity, &self.field)
    }

    /// The key value, when it could be encoded.
    pub const fn key(&self) -> Option<&AspectValue> {
        self.key.as_ref()
    }
}

worth_query_admission::query_denial_report!(WorthQueryKeyedEntityRefusal, denial => {
    use worth_query_admission::query_denial_description as describe;
    match denial.outcome() {
        WorthQueryKeyedEntityOutcome::NotFound =>
            describe!("query.contracts.keyed_entity", NotFound, "No entity holds the key."),
        WorthQueryKeyedEntityOutcome::AlreadyExists =>
            describe!("query.contracts.keyed_entity", Conflict, "The entity key already exists."),
    }
});

impl std::error::Error for WorthQueryKeyedEntityRefusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

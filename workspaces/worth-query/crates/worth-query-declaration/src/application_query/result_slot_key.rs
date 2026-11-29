use worth_foundational::facade::ScalarAspectType;

use super::{ApplicationQueryCardinality, ApplicationQueryResultTraversalDirection};
use crate::application_query::ApplicationQueryResultFieldPresence;
use crate::portable_identity::WorthQueryPortableTypeIdentity;

mod field_match;
mod retained_backing;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ApplicationQueryResultSlotKey {
    query: WorthQueryPortableTypeIdentity,
    slot: WorthQueryPortableTypeIdentity,
    contract: ApplicationQueryResultSlotContract,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum ApplicationQueryResultSlotContract {
    Resource {
        facet: crate::application_resource::ApplicationResourceDisclosureFacet,
    },
    HistoryMetadata {
        facet: super::ApplicationHistoryMetadataFacet,
    },
    /// Identity, full membership/length and anchor-forward order are one result.
    Components {
        set: String,
        member: String,
        selection: super::ApplicationQueryComponentSelection,
        output_name: String,
    },
    Orbit {
        relation: String,
        from: String,
        to: String,
        output_name: String,
    },
    Field {
        entity: String,
        aspect: String,
        field: String,
        output_name: String,
        scalar_family: ScalarAspectType,
        value_type: WorthQueryPortableTypeIdentity,
        presence: ApplicationQueryResultFieldPresence,
        relation_field: bool,
    },
    Relation {
        relation: String,
        from: String,
        to: String,
        direction: ApplicationQueryResultTraversalDirection,
        output_name: String,
        cardinality: ApplicationQueryCardinality,
    },
    InspectionMetadata {
        binding: super::ApplicationQueryBindingReference,
        facet: super::ApplicationQueryInspectionMetadataFacet,
    },
}

pub(super) struct ApplicationQueryResultFieldSlotContract<'contract> {
    pub entity: &'contract str,
    pub aspect: &'contract str,
    pub field: &'contract str,
    pub output_name: &'contract str,
    pub scalar_family: ScalarAspectType,
    pub value_type: WorthQueryPortableTypeIdentity,
    pub presence: ApplicationQueryResultFieldPresence,
    pub relation_field: bool,
}

pub(super) struct ApplicationQueryResultRelationSlotContract<'contract> {
    pub relation: &'contract str,
    pub from: &'contract str,
    pub to: &'contract str,
    pub direction: ApplicationQueryResultTraversalDirection,
    pub output_name: &'contract str,
    pub cardinality: ApplicationQueryCardinality,
}

impl ApplicationQueryResultSlotKey {
    pub(super) fn inspection_metadata(
        binding: super::ApplicationQueryBindingReference,
        facet: super::ApplicationQueryInspectionMetadataFacet,
    ) -> Self {
        Self {
            query: binding.parts().query.clone(),
            slot: WorthQueryPortableTypeIdentity::declared(facet.name()),
            contract: ApplicationQueryResultSlotContract::InspectionMetadata { binding, facet },
        }
    }
    pub(crate) fn resource(
        resource: WorthQueryPortableTypeIdentity,
        facet: crate::application_resource::ApplicationResourceDisclosureFacet,
    ) -> Self {
        Self {
            query: resource,
            slot: WorthQueryPortableTypeIdentity::declared(facet.name()),
            contract: ApplicationQueryResultSlotContract::Resource { facet },
        }
    }
    pub(super) fn history_metadata(
        history: WorthQueryPortableTypeIdentity,
        facet: super::ApplicationHistoryMetadataFacet,
    ) -> Self {
        Self {
            query: history,
            slot: WorthQueryPortableTypeIdentity::declared(facet.name()),
            contract: ApplicationQueryResultSlotContract::HistoryMetadata { facet },
        }
    }

    pub(super) fn components(meaning: &super::ApplicationQueryComponentMeaning) -> Self {
        Self {
            query: meaning.query_identity(),
            slot: meaning.slot_identity(),
            contract: ApplicationQueryResultSlotContract::Components {
                set: meaning.set().into(),
                member: meaning.member().into(),
                selection: meaning.selection(),
                output_name: meaning.output_name().into(),
            },
        }
    }

    pub(super) fn orbit(
        query: WorthQueryPortableTypeIdentity,
        slot: WorthQueryPortableTypeIdentity,
        relation: &str,
        from: &str,
        to: &str,
        output_name: &str,
    ) -> Self {
        Self {
            query,
            slot,
            contract: ApplicationQueryResultSlotContract::Orbit {
                relation: relation.into(),
                from: from.into(),
                to: to.into(),
                output_name: output_name.into(),
            },
        }
    }
    /// The declared result name, when this slot carries a named result contract.
    pub fn output_name(&self) -> Option<&str> {
        match &self.contract {
            ApplicationQueryResultSlotContract::Components { output_name, .. }
            | ApplicationQueryResultSlotContract::Orbit { output_name, .. }
            | ApplicationQueryResultSlotContract::Field { output_name, .. }
            | ApplicationQueryResultSlotContract::Relation { output_name, .. } => Some(output_name),
            _ => None,
        }
    }

    pub fn query_identity(&self) -> WorthQueryPortableTypeIdentity {
        self.query.clone()
    }

    pub fn slot_identity(&self) -> WorthQueryPortableTypeIdentity {
        self.slot.clone()
    }

    pub(super) fn field(
        query: WorthQueryPortableTypeIdentity,
        slot: WorthQueryPortableTypeIdentity,
        contract: ApplicationQueryResultFieldSlotContract<'_>,
    ) -> Self {
        Self {
            query,
            slot,
            contract: ApplicationQueryResultSlotContract::Field {
                entity: contract.entity.to_owned(),
                aspect: contract.aspect.to_owned(),
                field: contract.field.to_owned(),
                output_name: contract.output_name.to_owned(),
                scalar_family: contract.scalar_family,
                value_type: contract.value_type,
                presence: contract.presence,
                relation_field: contract.relation_field,
            },
        }
    }

    pub(super) fn relation(
        query: WorthQueryPortableTypeIdentity,
        slot: WorthQueryPortableTypeIdentity,
        contract: ApplicationQueryResultRelationSlotContract<'_>,
    ) -> Self {
        Self {
            query,
            slot,
            contract: ApplicationQueryResultSlotContract::Relation {
                relation: contract.relation.to_owned(),
                from: contract.from.to_owned(),
                to: contract.to.to_owned(),
                direction: contract.direction,
                output_name: contract.output_name.to_owned(),
                cardinality: contract.cardinality,
            },
        }
    }
}

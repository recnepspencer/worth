//! The entity key or owned-relation law behind a refused session run.
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationUncommitted as Uncommitted, WorthQueryKeyedEntityRefusal,
    WorthQueryOwnedRelationRefusal,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequestMutationDenial as Request;

use super::WorthQuerySessionRunDenial;

impl<DomainDenial> WorthQuerySessionRunDenial<DomainDenial> {
    /// The entity type, field and key a `NotFound` or `AlreadyExists` refusal
    /// names: a handler's `resolve_entity` miss, an unresolved scope key, or a
    /// unique-key collision. `None` for every other refusal.
    ///
    /// For a message, `field_label()` names the field in words with its entity
    /// once, even when the declared name repeats the entity:
    ///
    /// ```
    /// use worth_query_host::facade::primary_graph::WorthQueryKeyedEntityRefusal;
    /// let order = WorthQueryKeyedEntityRefusal::not_found("Order", "OrderOrderId", None);
    /// assert_eq!(order.field(), "OrderOrderId");
    /// assert_eq!(order.field_label(), "order id");
    /// let sku = WorthQueryKeyedEntityRefusal::already_exists("Item", "SKUCode", None);
    /// assert_eq!(sku.field_label(), "item sku code");
    /// ```
    pub fn keyed_entity(&self) -> Option<&WorthQueryKeyedEntityRefusal> {
        match self {
            Self::Request(request) => match request.as_ref() {
                Request::Handler(denial) => denial.keyed_entity(),
                Request::ScopeResolution(denial) => denial.keyed_entity(),
                _ => None,
            },
            Self::Uncommitted(uncommitted) => match uncommitted.as_ref() {
                Uncommitted::Denied(denial) => denial.keyed_entity(),
                _ => None,
            },
            _ => None,
        }
    }

    /// The owned-relation law the commit broke: a second child under one owner
    /// and key, or a cascade an outside relation restricts. `None` for every
    /// other refusal.
    pub fn owned_relation(&self) -> Option<WorthQueryOwnedRelationRefusal> {
        let Self::Uncommitted(uncommitted) = self else {
            return None;
        };
        match uncommitted.as_ref() {
            Uncommitted::Denied(denial) => denial.owned_relation(),
            _ => None,
        }
    }
}

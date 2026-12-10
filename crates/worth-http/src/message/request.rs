//! What a route handler reads: the authenticated principal, the matched
//! path parameters, the headers and the bounded body. The principal comes
//! from the verified TLS peer or bearer credential, never from a header
//! the caller wrote.

use std::collections::BTreeMap;

use bytes::Bytes;
use http::{HeaderMap, Method};
use worth_query_decl::{EntityRef, WorthEntity};
use worth_query_host::{EntityId, Error as HostError};

use super::hex::parse_entity_hex;

/// The parts of a request known before its body is read.
pub(crate) struct RequestHead {
    pub(crate) method: Method,
    pub(crate) path: String,
    pub(crate) query: Option<String>,
    pub(crate) headers: HeaderMap,
    pub(crate) params: BTreeMap<String, String>,
    pub(crate) principal: EntityId,
}

/// One admitted, authenticated request as a handler sees it.
pub struct RouteRequest {
    head: RequestHead,
    body: Bytes,
}

impl RouteRequest {
    pub(crate) fn new(head: RequestHead, body: Bytes) -> Self {
        Self { head, body }
    }

    /// The authenticated principal the request acts as.
    pub fn principal(&self) -> EntityId {
        self.head.principal
    }

    pub fn method(&self) -> &Method {
        &self.head.method
    }

    pub fn path(&self) -> &str {
        &self.head.path
    }

    /// The raw query string, without its `?`.
    pub fn query(&self) -> Option<&str> {
        self.head.query.as_deref()
    }

    /// Path parameter `name` of the route pattern (`{name}`).
    pub fn param(&self, name: &str) -> Option<&str> {
        self.head.params.get(name).map(String::as_str)
    }

    /// Path parameter `name` as an entity id ([`entity_hex`](crate::entity_hex)
    /// text); a missing or malformed one refuses as a missing field.
    pub fn entity(&self, name: &str) -> Result<EntityId, HostError> {
        self.param(name).and_then(parse_entity_hex).ok_or_else(|| {
            HostError::from(worth_query_decl::Error::MissingField {
                field: name.to_owned(),
            })
        })
    }

    /// Path parameter `name` as a row of `E`.
    pub fn entity_ref<E: WorthEntity>(&self, name: &str) -> Result<EntityRef<E>, HostError> {
        Ok(EntityRef::new(self.entity(name)?)?)
    }

    /// Header `name` when it is present once and visible ASCII.
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut values = self.head.headers.get_all(name).iter();
        let value = values.next()?;
        match values.next() {
            Some(_) => None,
            None => value.to_str().ok(),
        }
    }

    /// How many times header `name` is present.
    pub(crate) fn header_count(&self, name: &str) -> usize {
        self.head.headers.get_all(name).iter().count()
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

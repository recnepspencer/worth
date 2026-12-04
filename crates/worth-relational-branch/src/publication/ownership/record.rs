//! The single payload grammar of the Native-private current ownership records.
use crate::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaning;
use crate::{
    history::data::{CanonicalRequiredOutputOrigin, CanonicalRequiredOutputRelation, CommitId},
    identity::data::EntityId,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use worth_foundational::facade::{
    AspectKey, AspectValue, AuthoritativeRecordAspectState, ContractValidatedAspectValueView,
    FieldKey,
};

#[derive(Debug, Serialize, Deserialize)]
pub struct Catalog {
    pub scope: EntityId,
    pub routes: Vec<Route>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Route {
    pub meaning: RequiredOutputPublicationMeaning,
    pub publication: CommitId,
    pub digest: [u8; 32],
}
pub mod origin_commitment;
pub mod origin_entries;
pub mod origin_header;
pub mod origin_readback;

#[derive(Debug)]
pub struct Publication {
    pub origin: Arc<CanonicalRequiredOutputOrigin>,
    pub ordinal: usize,
    pub custody: CommitId,
    pub membership: origin_commitment::OriginCommitment,
}
impl Publication {
    pub fn custody(&self) -> CommitId {
        self.custody
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicationReference<'a> {
    pub origin: origin_header::OriginHeader<'a>,
    pub ordinal: usize,
    pub custody: CommitId,
    pub membership: origin_commitment::OriginRoots,
}
impl<'a> PublicationReference<'a> {
    pub fn new(
        origin: &'a CanonicalRequiredOutputOrigin,
        ordinal: usize,
        custody: CommitId,
        membership: origin_commitment::OriginRoots,
    ) -> Self {
        Self {
            origin: origin_header::OriginHeader::from_origin(origin),
            ordinal,
            custody,
            membership,
        }
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Edge {
    pub publication: CommitId,
    pub edge: CanonicalRequiredOutputRelation,
}
/// Custody binds identity, birth and endpoints. Write continuity belongs to the
/// latest canonical origin. The stored witness retains its original receipt
/// bytes for codec compatibility; those historical write positions do not
/// require rewriting an unchanged custody claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationClaim {
    pub id: crate::identity::data::RelationId,
    kind: crate::identity::data::KindId,
    source: EntityId,
    target: EntityId,
    birth: CommitId,
}
impl From<&CanonicalRequiredOutputRelation> for RelationClaim {
    fn from(edge: &CanonicalRequiredOutputRelation) -> Self {
        Self {
            id: edge.id,
            kind: edge.kind,
            source: edge.source,
            target: edge.target,
            birth: edge.birth,
        }
    }
}
impl RelationClaim {
    pub fn matches(&self, edge: &CanonicalRequiredOutputRelation) -> bool {
        self == &Self::from(edge)
    }
}

pub fn fields<'a>(
    state: &'a AuthoritativeRecordAspectState,
    aspect: &str,
) -> Option<(CommitId, &'a [u8])> {
    fields_at(state, &AspectKey::new(aspect)?)
}

fn fields_at<'a>(
    state: &'a AuthoritativeRecordAspectState,
    aspect: &AspectKey,
) -> Option<(CommitId, &'a [u8])> {
    use std::sync::LazyLock;
    static PUBLICATION: LazyLock<FieldKey> =
        LazyLock::new(|| FieldKey::new("publication").expect("fixed ownership field"));
    static PAYLOAD: LazyLock<FieldKey> =
        LazyLock::new(|| FieldKey::new("payload").expect("fixed ownership field"));
    let ContractValidatedAspectValueView::Struct(fields) = state.get(aspect)?.view() else {
        return None;
    };
    let AspectValue::UInt64(publication) = fields.get(&PUBLICATION)? else {
        return None;
    };
    let AspectValue::String(payload) = fields.get(&PAYLOAD)? else {
        return None;
    };
    Some((CommitId(*publication), payload.raw_text()?.as_bytes()))
}

/// The catalog and independent presence both describe this immutable row.
pub fn route_matches(row: &Publication, digest: &[u8; 32], route: &Route) -> bool {
    row.origin.meaning == route.meaning
        && row.origin.commit.commit_id == route.publication
        && digest == &route.digest
}

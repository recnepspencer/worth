//! Decoding of the positional snapshot wire (see `encoding`). Exactly one
//! byte form decodes to each snapshot: a kind that writes the primary schema
//! explicitly, omits it without a primary, carries an unknown policy tag, or
//! any slot missing or added, is refused.
use super::encoding::{primary, Primary, KIND_LEN, PARTS_LEN, RELATION_LEN};
use super::{
    SchemaAuthorityKindSnapshot, SchemaAuthorityRelationSnapshot, SchemaAuthoritySnapshotParts,
};
use crate::config::data::{CascadeDeletePolicy, CrossContextPolicy};
use crate::identity::data::KindId;
use crate::schema::data::{
    AspectContractPlanRevision, RelationIntegrityPlanRevision, SchemaId, SchemaVersionId,
};
use serde::de::{DeserializeSeed, Error, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::fmt;
use std::marker::PhantomData;

impl<'de> Deserialize<'de> for SchemaAuthoritySnapshotParts {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_tuple(PARTS_LEN, PartsVisitor)
    }
}

/// The kind's schema identity from its wire `schema` slot.
pub(super) fn resolve_schema(
    primary: Primary<'_>,
    schema: Option<(SchemaId, SchemaVersionId)>,
) -> Result<(SchemaId, SchemaVersionId), &'static str> {
    match (schema, primary) {
        (None, Some((schema_id, version))) => Ok((schema_id.clone(), version)),
        (None, None) => Err("a kind omits its schema without a primary schema"),
        (Some(explicit), Some((schema_id, version)))
            if explicit.0 == *schema_id && explicit.1 == version =>
        {
            Err("a kind repeats the primary schema explicitly")
        }
        (Some(explicit), _) => Ok(explicit),
    }
}

fn element<'de, A: SeqAccess<'de>, T: Deserialize<'de>>(
    seq: &mut A,
    index: usize,
    expected: &dyn serde::de::Expected,
) -> Result<T, A::Error> {
    seq.next_element()?
        .ok_or_else(|| A::Error::invalid_length(index, expected))
}

fn finish<'de, A: SeqAccess<'de>>(
    seq: &mut A,
    len: usize,
    expected: &dyn serde::de::Expected,
) -> Result<(), A::Error> {
    match seq.next_element::<IgnoredAny>()? {
        Some(_) => Err(A::Error::invalid_length(len + 1, expected)),
        None => Ok(()),
    }
}

struct PartsVisitor;

impl<'de> Visitor<'de> for PartsVisitor {
    type Value = SchemaAuthoritySnapshotParts;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a {PARTS_LEN}-slot positional schema authority snapshot")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let primary_schema_id: Option<SchemaId> = element(&mut seq, 0, &self)?;
        let primary_schema_version_id = element(&mut seq, 1, &self)?;
        let inherited = primary(&primary_schema_id, primary_schema_version_id);
        let entity_kinds = seq
            .next_element_seed(KindsSeed::<KindVisitor>::new(inherited))?
            .ok_or_else(|| A::Error::invalid_length(2, &self))?;
        let relation_kinds = seq
            .next_element_seed(KindsSeed::<RelationVisitor>::new(inherited))?
            .ok_or_else(|| A::Error::invalid_length(3, &self))?;
        let parts = SchemaAuthoritySnapshotParts {
            entity_kinds,
            relation_kinds,
            derived_relations: element(&mut seq, 4, &self)?,
            projected_member_domains: element(&mut seq, 5, &self)?,
            content_formats: element(&mut seq, 6, &self)?,
            persistent_name_schemes: element(&mut seq, 7, &self)?,
            kind_name_schemes: element(&mut seq, 8, &self)?,
            primary_schema_id,
            primary_schema_version_id,
        };
        finish(&mut seq, PARTS_LEN, &self)?;
        Ok(parts)
    }
}

/// One positional kind visitor that resolves its schema slot.
trait KindWire {
    type Kind;
    const LEN: usize;
}

struct KindsSeed<'p, V> {
    primary: Primary<'p>,
    kind: PhantomData<V>,
}

impl<'p, V> KindsSeed<'p, V> {
    fn new(primary: Primary<'p>) -> Self {
        Self {
            primary,
            kind: PhantomData,
        }
    }
}

impl<'de, 'p, V> DeserializeSeed<'de> for KindsSeed<'p, V>
where
    V: KindWire + From<Primary<'p>> + Visitor<'de, Value = <V as KindWire>::Kind>,
{
    type Value = Vec<V::Kind>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de, 'p, V> Visitor<'de> for KindsSeed<'p, V>
where
    V: KindWire + From<Primary<'p>> + Visitor<'de, Value = <V as KindWire>::Kind>,
{
    type Value = Vec<V::Kind>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a sequence of positional schema kinds")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        // Serde's own cautious bound, so the decoded quote's vector storage holds.
        let cautious = (1024 * 1024 / size_of::<V::Kind>().max(1)).max(1);
        let mut kinds = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(cautious));
        while let Some(kind) = seq.next_element_seed(KindSeed(V::from(self.primary)))? {
            kinds.push(kind);
        }
        Ok(kinds)
    }
}

struct KindSeed<V>(V);

impl<'de, V> DeserializeSeed<'de> for KindSeed<V>
where
    V: KindWire + Visitor<'de, Value = <V as KindWire>::Kind>,
{
    type Value = V::Kind;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_tuple(V::LEN, self.0)
    }
}

struct KindVisitor<'p>(Primary<'p>);

impl KindWire for KindVisitor<'_> {
    type Kind = SchemaAuthorityKindSnapshot;
    const LEN: usize = KIND_LEN;
}

impl<'p> From<Primary<'p>> for KindVisitor<'p> {
    fn from(primary: Primary<'p>) -> Self {
        Self(primary)
    }
}

impl<'de> Visitor<'de> for KindVisitor<'_> {
    type Value = SchemaAuthorityKindSnapshot;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a {KIND_LEN}-slot positional entity kind")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let kind_id: KindId = element(&mut seq, 0, &self)?;
        let kind_name: String = element(&mut seq, 1, &self)?;
        let schema = element(&mut seq, 2, &self)?;
        let (schema_id, schema_version_id) =
            resolve_schema(self.0, schema).map_err(A::Error::custom)?;
        let aspect_plan_revision: AspectContractPlanRevision = element(&mut seq, 3, &self)?;
        finish(&mut seq, KIND_LEN, &self)?;
        Ok(SchemaAuthorityKindSnapshot {
            kind_id,
            kind_name,
            schema_id,
            schema_version_id,
            aspect_plan_revision,
        })
    }
}

struct RelationVisitor<'p>(Primary<'p>);

impl KindWire for RelationVisitor<'_> {
    type Kind = SchemaAuthorityRelationSnapshot;
    const LEN: usize = RELATION_LEN;
}

impl<'p> From<Primary<'p>> for RelationVisitor<'p> {
    fn from(primary: Primary<'p>) -> Self {
        Self(primary)
    }
}

impl<'de> Visitor<'de> for RelationVisitor<'_> {
    type Value = SchemaAuthorityRelationSnapshot;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a {RELATION_LEN}-slot positional relation kind")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let kind_id: KindId = element(&mut seq, 0, &self)?;
        let kind_name: String = element(&mut seq, 1, &self)?;
        let schema = element(&mut seq, 2, &self)?;
        let (schema_id, schema_version_id) =
            resolve_schema(self.0, schema).map_err(A::Error::custom)?;
        let aspect_plan_revision: AspectContractPlanRevision = element(&mut seq, 3, &self)?;
        let relation_integrity_plan_revision: RelationIntegrityPlanRevision =
            element(&mut seq, 4, &self)?;
        let cross_context_policy = match element::<_, u8>(&mut seq, 5, &self)? {
            0 => CrossContextPolicy::AllowExplicit,
            1 => CrossContextPolicy::SchemaControlled,
            2 => CrossContextPolicy::Forbid,
            _ => return Err(A::Error::custom("unknown cross-context policy tag")),
        };
        let cascade_delete_policy = match element::<_, u8>(&mut seq, 6, &self)? {
            0 => CascadeDeletePolicy::RetainDanglingForAudit,
            1 => CascadeDeletePolicy::CascadeDeleteRelations,
            _ => return Err(A::Error::custom("unknown cascade-delete policy tag")),
        };
        finish(&mut seq, RELATION_LEN, &self)?;
        Ok(SchemaAuthorityRelationSnapshot {
            kind_id,
            kind_name,
            schema_id,
            schema_version_id,
            aspect_plan_revision,
            relation_integrity_plan_revision,
            cross_context_policy,
            cascade_delete_policy,
        })
    }
}

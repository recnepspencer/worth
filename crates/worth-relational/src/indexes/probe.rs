//! Read dependencies shared by queries, scoped laws and publication.
use super::{IndexSet, IndexedChange, KeyProbe};
use crate::schema::{IndexDecl, IndexQuery, Schema};
use std::collections::BTreeSet;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_value::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum IndexProbe {
    Selection {
        audience: Option<worth_authz::Audience>,
        owner: Option<EntityId>,
        aspect: SchemaAspectId,
        query: IndexQuery,
        seen: Vec<EntityId>,
    },
    Gap {
        aspect: SchemaAspectId,
        owner: Option<EntityId>,
        audience: Option<worth_authz::Audience>,
        range: super::KeyRange,
        seen: Vec<(Vec<u8>, EntityId)>,
    },
    Producer {
        watch: super::Watch,
        seen: super::settlement::Observation,
    },
    Group {
        aspect: SchemaAspectId,
        owner: EntityId,
        bucket: i64,
        seen: (u64, i128),
    },
}

impl IndexSet {
    pub(crate) fn answer(
        &self,
        schema: &Schema,
        query: &IndexQuery,
        aspect: SchemaAspectId,
        owner: Option<EntityId>,
    ) -> Result<Vec<EntityId>, crate::Error> {
        if let Some(owner) = owner {
            return self.owned(schema, aspect, owner, query);
        }
        let keys = |probe| self.keys(schema, aspect, probe);
        let mut found = match query {
            IndexQuery::Exact(key) => keys(KeyProbe::Exact(key)),
            IndexQuery::All(set) => keys(KeyProbe::All(set)),
            IndexQuery::Any(set) => keys(KeyProbe::Any(set)),
            IndexQuery::Range(lo, hi) => keys(KeyProbe::Range(lo, hi)),
            IndexQuery::Neighbor { .. } => {
                return Err(crate::Error::Schema("neighbor requires a disclosed seek"))
            }
            IndexQuery::Stab(point) => self.stab(schema, aspect, point),
            IndexQuery::Spatial(area) | IndexQuery::Overlap(area, _) => {
                self.spatial(schema, aspect, area)
            }
        }?
        .ok_or(crate::Error::Schema("probe requires its installed index"))?;
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }
}

/// The keys a stage removed or installed. These are computed once at
/// acceptance, never by rerunning an extractor for each later reader.
pub(crate) enum IndexImpact {
    Ordered(SchemaAspectId, EntityId, Vec<u8>),
    Keys(SchemaAspectId, EntityId, BTreeSet<Vec<u8>>),
    Interval(SchemaAspectId, EntityId, Vec<u8>, Vec<u8>),
    Spatial(SchemaAspectId, EntityId, Aabb),
    Bounds(SchemaAspectId, EntityId, ([f64; 3], [f64; 3])),
}

impl IndexSet {
    pub(crate) fn impacts(
        &self,
        schema: &Schema,
        changes: &[IndexedChange<'_>],
        staged: &crate::schema::Staged,
    ) -> Result<Vec<(Option<EntityId>, IndexImpact)>, crate::Error> {
        let blobs = crate::schema::Blobs::stored(&self.pages).staged(staged);
        let mut impacts = Vec::new();
        for change in changes {
            let aspect = change.key.aspect();
            let entity = change.key.entity();
            for decl in schema
                .indexes()
                .iter()
                .filter(|decl| decl.aspect() == aspect)
            {
                for (image, owner) in [change.before, change.after].into_iter().zip(change.owners) {
                    let Some(fields) = image else { continue };
                    match *decl {
                        IndexDecl::Multikey { .. } => {
                            let keys = Self::row_keys(schema, decl, fields, blobs)?;
                            impacts.push((
                                owner,
                                IndexImpact::Keys(aspect, entity, super::keys_of(&keys)),
                            ));
                        }
                        IndexDecl::Interval { low, high, .. } => {
                            if let Some((a, b)) = super::interval_of(fields, low, high) {
                                impacts.push((owner, IndexImpact::Interval(aspect, entity, a, b)));
                            }
                        }
                        IndexDecl::Spatial { .. } => impacts.push((
                            owner,
                            IndexImpact::Spatial(aspect, entity, super::aabb_of(fields)?),
                        )),
                        IndexDecl::Ordered { field, .. } => {
                            if let Some(key) = fields.get(field).and_then(Value::ordered_key) {
                                impacts.push((owner, IndexImpact::Ordered(aspect, entity, key)));
                            }
                        }
                        IndexDecl::Text { .. }
                        | IndexDecl::Arena { .. }
                        | IndexDecl::GroupSum { .. } => {}
                    }
                }
            }
        }
        Ok(impacts)
    }
}

impl IndexProbe {
    pub(crate) fn intersects(&self, (changed, impact): &(Option<EntityId>, IndexImpact)) -> bool {
        if let Self::Gap {
            aspect,
            owner,
            range,
            ..
        } = self
        {
            return (owner.is_none() || owner == changed)
                && matches!(impact, IndexImpact::Ordered(id, _, key) if id == aspect && range.contains(key));
        }
        let Self::Selection {
            aspect,
            query,
            owner,
            ..
        } = self
        else {
            return true;
        };
        if owner.is_some() && owner != changed {
            return false;
        }
        match impact {
            IndexImpact::Keys(id, _, keys) if id == aspect => {
                let probe = match query {
                    IndexQuery::Exact(k) => KeyProbe::Exact(k),
                    IndexQuery::Any(k) => KeyProbe::Any(k),
                    IndexQuery::All(k) => KeyProbe::All(k),
                    IndexQuery::Range(lo, hi) => KeyProbe::Range(lo, hi),
                    IndexQuery::Neighbor { .. }
                    | IndexQuery::Stab(_)
                    | IndexQuery::Spatial(_)
                    | IndexQuery::Overlap(..) => return false,
                };
                Wanted::of(probe).matches(keys)
            }
            IndexImpact::Interval(id, _, lo, hi) => {
                id == aspect
                    && matches!(query,IndexQuery::Stab(p) if Value::ordered_key(p).is_some_and(|v|lo<=&v && &v<=hi))
            }
            IndexImpact::Spatial(id, _, area) => {
                id == aspect && matches!(query,IndexQuery::Spatial(p) if p.intersects(area))
            }
            IndexImpact::Bounds(id, _, area) => {
                id == aspect && matches!(query,IndexQuery::Overlap(_,p) if meets(p,area))
            }
            IndexImpact::Ordered(..) | IndexImpact::Keys(..) => false,
        }
    }
}
pub(crate) fn meets(a: &([f64; 3], [f64; 3]), b: &([f64; 3], [f64; 3])) -> bool {
    a.0.iter()
        .zip(b.1)
        .chain(b.0.iter().zip(a.1))
        .all(|(lo, hi)| *lo <= hi)
}

/// A multikey probe in key bytes.
pub(crate) enum Wanted {
    All(Vec<Vec<u8>>),
    Any(Vec<Vec<u8>>),
    Range(Vec<u8>, Vec<u8>),
    Nothing,
}

impl Wanted {
    pub(crate) fn of(probe: KeyProbe<'_>) -> Self {
        let bytes = |keys: &[Value]| {
            keys.iter()
                .map(Value::ordered_key)
                .collect::<Option<Vec<_>>>()
        };
        match probe {
            KeyProbe::Exact(key) => {
                Value::ordered_key(key).map_or(Self::Nothing, |key| Self::All(vec![key]))
            }
            KeyProbe::All(keys) if !keys.is_empty() => bytes(keys).map_or(Self::Nothing, Self::All),
            KeyProbe::All(_) => Self::Nothing,
            KeyProbe::Any(keys) => Self::Any(keys.iter().filter_map(Value::ordered_key).collect()),
            KeyProbe::Range(low, high) => match (Value::ordered_key(low), Value::ordered_key(high))
            {
                (Some(low), Some(high)) if low <= high => Self::Range(low, high),
                _ => Self::Nothing,
            },
        }
    }

    pub(crate) fn matches(&self, keys: &BTreeSet<Vec<u8>>) -> bool {
        match self {
            Self::All(wanted) => wanted.iter().all(|key| keys.contains(key)),
            Self::Any(wanted) => wanted.iter().any(|key| keys.contains(key)),
            Self::Range(low, high) => keys.range(low.clone()..=high.clone()).next().is_some(),
            Self::Nothing => false,
        }
    }
}

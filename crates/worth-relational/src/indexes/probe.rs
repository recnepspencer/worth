//! Read dependencies shared by queries, scoped laws and publication.
use super::{IndexSet, IndexedChange};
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

/// The keys a stage removed or installed. These are computed once at
/// acceptance, never by rerunning an extractor for each later reader.
pub(crate) enum IndexImpact {
    Ordered(SchemaAspectId, EntityId, Vec<u8>),
    Keys(SchemaAspectId, EntityId, BTreeSet<Vec<u8>>),
    Interval(SchemaAspectId, EntityId, Vec<u8>, Vec<u8>),
    Spatial(SchemaAspectId, EntityId, Aabb),
    Bounds(SchemaAspectId, EntityId, ([f64; 3], [f64; 3]), Vec<u8>),
}

impl IndexSet {
    pub(crate) fn impacts(
        &self,
        schema: &Schema,
        changes: &[IndexedChange<'_>],
    ) -> Result<Vec<(Option<EntityId>, IndexImpact)>, crate::Error> {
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
                            let keys = Self::row_keys(schema, decl, fields, &self.pages)?;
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
            IndexImpact::Keys(id, _, keys) if id == aspect => query
                .keys()
                .map(super::KeyProbe::matcher)
                .is_some_and(|matches| matches(keys)),
            IndexImpact::Interval(id, _, lo, hi) => {
                id == aspect
                    && matches!(query,IndexQuery::Stab(p) if Value::ordered_key(p).is_some_and(|v|lo<=&v && &v<=hi))
            }
            IndexImpact::Spatial(id, _, area) => {
                id == aspect && matches!(query,IndexQuery::Spatial(p) if p.intersects(area))
            }
            IndexImpact::Bounds(id, _, area, key) => {
                id == aspect
                    && matches!(query,IndexQuery::Overlap(_,p,k) if key == k && IndexQuery::overlaps(p, area))
            }
            IndexImpact::Ordered(..) | IndexImpact::Keys(..) => false,
        }
    }
}

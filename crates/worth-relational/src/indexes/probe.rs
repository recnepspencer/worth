//! Read dependencies shared by queries, scoped laws and publication.
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum IndexProbe {
    Selection {
        aspect: SchemaAspectId,
        query: IndexQuery,
        seen: Vec<EntityId>,
    },
    Group {
        aspect: SchemaAspectId,
        owner: EntityId,
        bucket: i64,
        seen: (u64, i128),
    },
}

/// A physical predicate over one installed index aspect.
#[derive(Clone, Debug, PartialEq)]
pub enum IndexQuery {
    Exact(worth_value::Value),
    All(Vec<worth_value::Value>),
    Any(Vec<worth_value::Value>),
    Range(worth_value::Value, worth_value::Value),
    Stab(worth_value::Value),
    Spatial(Aabb),
}

impl IndexQuery {
    pub(crate) fn answer(
        &self,
        schema: &crate::schema::Schema,
        indexes: &super::IndexSet,
        aspect: SchemaAspectId,
    ) -> Result<Vec<EntityId>, crate::Error> {
        use super::KeyProbe;
        let keys = |probe| indexes.keys(schema, aspect, probe);
        let mut found = match self {
            Self::Exact(key) => keys(KeyProbe::Exact(key)),
            Self::All(set) => keys(KeyProbe::All(set)),
            Self::Any(set) => keys(KeyProbe::Any(set)),
            Self::Range(lo, hi) => keys(KeyProbe::Range(lo, hi)),
            Self::Stab(point) => indexes.stab(schema, aspect, point),
            Self::Spatial(area) => indexes.spatial(schema, aspect, area),
        }?
        .ok_or(crate::Error::Schema("probe requires its installed index"))?;
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }
}

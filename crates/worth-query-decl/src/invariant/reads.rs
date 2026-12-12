//! Predicates shared between disclosed queries and trusted transition rules.
use super::{FollowDirection, ScopeRows, StoredRow};
use crate::{EntityRef, Error, WorthEntity, WorthIndex, WorthOwned, WorthRelation};
use worth_id::EntityId;
use worth_value::Value;

/// A probe of a declared postings, interval or spatial index.
#[derive(Clone, Debug)]
pub enum IndexProbe {
    /// Rows posted under this key.
    Exact(Value),
    /// Rows posted under every key.
    All(Vec<Value>),
    /// Rows posted under any key.
    Any(Vec<Value>),
    /// Rows posted under a key in `low..=high`.
    Range(Value, Value),
    /// Rows of an interval index whose interval holds the point.
    Stab(Value),
    /// Rows of a spatial index whose box shares a point with this encoded
    /// `SpatialBox` ([`IndexProbe::overlapping`]).
    Overlaps(Value),
}

impl IndexProbe {
    /// Rows of a spatial index whose box meets `area`.
    pub fn overlapping<const D: usize>(area: crate::SpatialBox<D>) -> Result<Self, Error> {
        Ok(Self::Overlaps(crate::FieldType::to_value(area)?))
    }
}

/// Lookups supplied only during a changed-row gate decision.
// v2-guard: plain-data
pub struct GateReads<'a> {
    pub probe:
        &'a dyn Fn(&'static str, Option<EntityId>, &IndexProbe) -> Result<Vec<StoredRow>, Error>,
    pub before: &'a dyn Fn(&'static str, EntityId, FollowDirection) -> Result<Vec<EntityId>, Error>,
}

impl<E: WorthEntity> ScopeRows<'_, E> {
    fn reader(&self) -> Result<&GateReads<'_>, Error> {
        self.reads
            .as_ref()
            .ok_or_else(|| Error::invalid("gate", "lookups require a changed-row gate"))
    }

    /// Matching surviving rows in the candidate, including unchanged hits.
    pub fn probe<I: WorthIndex<On = E>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<Vec<(EntityRef<E>, E)>, Error> {
        self.select::<I>(None, probe)
    }

    /// Matching surviving rows in one owner's candidate partition.
    pub fn probe_owned<I: WorthIndex<On = E>>(
        &self,
        owner: EntityRef<<E as WorthOwned>::Parent>,
        probe: &IndexProbe,
    ) -> Result<Vec<(EntityRef<E>, E)>, Error>
    where
        E: WorthOwned,
    {
        self.select::<I>(Some(owner.id()), probe)
    }

    fn select<I: WorthIndex<On = E>>(
        &self,
        owner: Option<EntityId>,
        probe: &IndexProbe,
    ) -> Result<Vec<(EntityRef<E>, E)>, Error> {
        let hits = (self.reader()?.probe)(I::INDEX.name(), owner, probe)?;
        ScopeRows::<E>::admit(&hits, &[])?
            .iter()
            .map(|r| Ok((r.id(), r.decode()?)))
            .collect()
    }

    /// Incoming endpoints on the prior head, including links lost on deletion.
    pub fn sources_before<R: WorthRelation<To = E>>(
        &self,
        id: EntityRef<E>,
    ) -> Result<Vec<EntityRef<R::From>>, Error> {
        (self.reader()?.before)(R::RELATION.name(), id.id(), FollowDirection::Sources)?
            .into_iter()
            .map(EntityRef::new)
            .collect()
    }

    /// Outgoing endpoints on the prior head for a row in this change.
    pub fn targets_before<R: WorthRelation<From = E>>(
        &self,
        id: EntityRef<E>,
    ) -> Result<Vec<EntityRef<R::To>>, Error> {
        (self.reader()?.before)(R::RELATION.name(), id.id(), FollowDirection::Targets)?
            .into_iter()
            .map(EntityRef::new)
            .collect()
    }
}

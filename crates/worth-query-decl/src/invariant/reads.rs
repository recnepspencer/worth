//! Predicates shared between disclosed queries and trusted transition rules.
use super::{EdgeDirection, InvariantScope, ScopeRows, StoredRow, Violation};
use crate::{EntityRef, Error, WorthEntity, WorthIndex, WorthOwned, WorthRelation};
use worth_id::EntityId;
use worth_value::Value;

/// A probe of a declared ordered, postings, interval or spatial index.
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
    /// All visible rows tied at the greatest ordered key below `key`
    /// (or equal if inclusive), in entity order. An optional inclusive
    /// lower endpoint confines the search. Supply all declared components
    /// in order, including any discriminator, for both operands.
    Predecessor {
        key: Vec<Value>,
        inclusive: bool,
        lower: Option<Vec<Value>>,
    },
    /// All visible ties at the least key above `key` (or equal if
    /// inclusive), in entity order. The optional upper endpoint is inclusive.
    Successor {
        key: Vec<Value>,
        inclusive: bool,
        upper: Option<Vec<Value>>,
    },
    /// Rows of an interval index whose interval holds the point.
    Stab(Value),
    /// Rows of a spatial index whose box shares a point with this encoded
    /// `SpatialBox` ([`IndexProbe::overlapping`]).
    Overlaps(Value),
    /// Equality key and encoded box for a partitioned spatial index.
    OverlapsIn(Value, Value),
}

impl IndexProbe {
    /// Strict predecessor with no lower bound within the selected partition.
    pub fn pred(key: impl Into<Vec<Value>>) -> Self {
        Self::Predecessor {
            key: key.into(),
            inclusive: false,
            lower: None,
        }
    }

    /// Strict successor with no upper bound within the selected partition.
    pub fn succ(key: impl Into<Vec<Value>>) -> Self {
        Self::Successor {
            key: key.into(),
            inclusive: false,
            upper: None,
        }
    }

    /// Rows in one equality partition whose box meets `area`.
    pub fn overlapping_in<const D: usize>(
        partition: impl crate::FieldType + Eq,
        area: crate::SpatialBox<D>,
    ) -> Result<Self, Error> {
        Ok(Self::OverlapsIn(
            partition.to_value()?,
            crate::FieldType::to_value(area)?,
        ))
    }

    /// Rows of a spatial index whose box meets `area`.
    pub fn overlapping<const D: usize>(area: crate::SpatialBox<D>) -> Result<Self, Error> {
        Ok(Self::Overlaps(crate::FieldType::to_value(area)?))
    }
}

/// What the host hands a check beside its rows, in every scope.
// v2-guard: plain-data
pub struct CheckReads<'a> {
    /// Charges work units to the request deciding the rule; refused once
    /// that request was stopped or passed its budget.
    pub charge: &'a dyn Fn(u64) -> Result<(), Error>,
    /// Supplied only for a changed-row decision.
    pub lookups: Option<GateReads<'a>>,
}

impl CheckReads<'_> {
    /// Only the rows a movement changed may look beyond themselves.
    pub(super) fn within(self, scope: InvariantScope) -> Self {
        let lookups = (self.lookups).filter(|_| scope == InvariantScope::Changed);
        Self { lookups, ..self }
    }
}

/// Lookups supplied only during a changed-row decision.
// v2-guard: plain-data
pub struct GateReads<'a> {
    pub work: &'a dyn Fn() -> u64,
    pub probe:
        &'a dyn Fn(&'static str, Option<EntityId>, &IndexProbe) -> Result<Vec<StoredRow>, Error>,
    pub before: &'a dyn Fn(&'static str, EntityId, EdgeDirection) -> Result<Vec<EntityId>, Error>,
}

impl<E: WorthEntity> ScopeRows<'_, E> {
    /// Charges `units` of work to the commit or preview deciding this scope,
    /// whatever the scope. A refusal ends that request with its own stop,
    /// even if the rule then passes or names a violation. Zero units only
    /// ask whether the request was stopped.
    pub fn charge(&self, units: u64) -> Result<(), Violation> {
        Ok(self.attempt.charge(units)?)
    }

    /// Work charged for lookups in this decision, including empty reads.
    pub fn lookup_work(&self) -> Result<u64, Error> {
        self.attempt.look_up(|reads| Ok((reads.work)()))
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
        let find = |reads: &GateReads<'_>| (reads.probe)(I::INDEX.name(), owner, probe);
        let hits = self.attempt.look_up(find)?;
        ScopeRows::<E>::admit(&hits, &[], self.attempt)?
            .iter()
            .map(|r| Ok((r.id(), r.decode()?)))
            .collect()
    }

    /// Incoming endpoints on the prior head, including links lost on deletion.
    pub fn sources_before<R: WorthRelation<To = E>>(
        &self,
        id: EntityRef<E>,
    ) -> Result<Vec<EntityRef<R::From>>, Error> {
        self.endpoints_before(R::RELATION.name(), id.id(), EdgeDirection::In)?
            .into_iter()
            .map(EntityRef::new)
            .collect()
    }

    /// Outgoing endpoints on the prior head for a row in this change.
    pub fn targets_before<R: WorthRelation<From = E>>(
        &self,
        id: EntityRef<E>,
    ) -> Result<Vec<EntityRef<R::To>>, Error> {
        self.endpoints_before(R::RELATION.name(), id.id(), EdgeDirection::Out)?
            .into_iter()
            .map(EntityRef::new)
            .collect()
    }

    fn endpoints_before(
        &self,
        relation: &'static str,
        id: EntityId,
        direction: EdgeDirection,
    ) -> Result<Vec<EntityId>, Error> {
        self.attempt
            .look_up(|reads| (reads.before)(relation, id, direction))
    }
}

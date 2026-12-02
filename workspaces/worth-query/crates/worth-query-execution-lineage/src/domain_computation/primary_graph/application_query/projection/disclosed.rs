use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_query::{
    ApplicationQueryMarkerIdentity, ApplicationQueryOptionalResultFieldRef,
    ApplicationQueryResultRelationCardinality, ApplicationQueryResultRelationRef,
    ApplicationQueryResultTraversal, ExactlyOneResult, ManyResults, OptionalOneResult,
};
use worth_query_declaration::facade::portable_identity::WorthQueryPortableType;
use worth_query_installation::facade::ApplicationReadableScalarValueBinding;

use super::{
    projection_denial, relation_cardinality_denial, WorthQueryApplicationProjectedRelation,
    WorthQueryApplicationProjectionDenial, WorthQueryApplicationProjectionDenialKind,
    WorthQueryApplicationProjectionRow, WorthQueryApplicationProjectionRows,
};

/// A value governed disclosure withheld: its classification and the disclosure
/// it requires.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationOmission {
    classification: String,
    required_disclosure: AspectValue,
}

/// A result value under governed disclosure: either disclosed or withheld.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationDisclosed<Value> {
    /// The value was disclosed to the caller.
    Disclosed(Value),
    /// The value was withheld; the omission says why.
    Omitted(WorthQueryApplicationOmission),
}

impl WorthQueryApplicationOmission {
    pub(super) fn lookup(
        governance: &dyn crate::ports::QueryGovernancePort,
        slot: &worth_query_declaration::facade::application_query::ApplicationQueryResultSlotKey,
    ) -> Option<Self> {
        governance
            .omission(slot)
            .map(|(classification, required_disclosure)| Self {
                classification: classification.to_string(),
                required_disclosure: required_disclosure.clone(),
            })
    }

    pub fn classification(&self) -> &str {
        &self.classification
    }

    pub const fn required_disclosure(&self) -> &AspectValue {
        &self.required_disclosure
    }
}

impl<Value> WorthQueryApplicationDisclosed<Value> {
    pub fn into_required(
        self,
        kind: WorthQueryApplicationProjectionDenialKind,
    ) -> Result<Value, WorthQueryApplicationProjectionDenial> {
        match self {
            Self::Disclosed(value) => Ok(value),
            Self::Omitted(omission) => Err(projection_denial(kind, omission.classification)),
        }
    }
}

impl<'row, Schema, Query> WorthQueryApplicationProjectionRow<'row, Schema, Query> {
    pub fn disclosed_optional_field<Slot, Entity, Aspect, Field, Value>(
        &self,
        selector: ApplicationQueryOptionalResultFieldRef<Query, Slot, Schema, Field>,
    ) -> Result<WorthQueryApplicationDisclosed<Option<Value>>, WorthQueryApplicationProjectionDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::Binding: ApplicationReadableScalarValueBinding,

        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        let projected = match self.disclosed_optional_projected(selector)? {
            WorthQueryApplicationDisclosed::Disclosed(Some(projected)) => projected,
            WorthQueryApplicationDisclosed::Disclosed(None) => {
                return Ok(WorthQueryApplicationDisclosed::Disclosed(None));
            }
            WorthQueryApplicationDisclosed::Omitted(omission) => {
                return Ok(WorthQueryApplicationDisclosed::Omitted(omission));
            }
        };
        let value = self
            .decode
            .decode::<Field::Binding>(
                selector.entity(),
                selector.aspect(),
                selector.field(),
                projected.value(),
            )
            .ok_or_else(|| {
                projection_denial(
                    WorthQueryApplicationProjectionDenialKind::FieldTypeMismatch,
                    projected.result_path(),
                )
            })?;
        Ok(WorthQueryApplicationDisclosed::Disclosed(Some(value)))
    }

    /// The projected, undecoded Optional field of this row; `None` when the
    /// row carries no value. A governed omission refuses as `FieldOmitted`.
    pub fn optional_projected_field<Slot, Entity, Aspect, Field, Value>(
        &self,
        selector: ApplicationQueryOptionalResultFieldRef<Query, Slot, Schema, Field>,
    ) -> Result<
        Option<&super::WorthQueryApplicationProjectedField>,
        WorthQueryApplicationProjectionDenial,
    >
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        self.disclosed_optional_projected(selector)?
            .into_required(WorthQueryApplicationProjectionDenialKind::FieldOmitted)
    }

    fn disclosed_optional_projected<Slot, Entity, Aspect, Field, Value>(
        &self,
        selector: ApplicationQueryOptionalResultFieldRef<Query, Slot, Schema, Field>,
    ) -> Result<
        WorthQueryApplicationDisclosed<Option<&super::WorthQueryApplicationProjectedField>>,
        WorthQueryApplicationProjectionDenial,
    >
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        let slot = selector.slot_key();
        if let Some(omission) = self.omission(&slot) {
            return Ok(WorthQueryApplicationDisclosed::Omitted(omission));
        }
        if !self.governance.is_disclosed(&slot) {
            return Err(projection_denial(
                WorthQueryApplicationProjectionDenialKind::FieldContractMismatch,
                selector.slot_type(),
            ));
        }
        let Some(projected) = self.node.field(selector.slot_type()) else {
            return Ok(WorthQueryApplicationDisclosed::Disclosed(None));
        };
        if !projected.matches_optional(&selector) {
            return Err(projection_denial(
                WorthQueryApplicationProjectionDenialKind::FieldContractMismatch,
                projected.result_path(),
            ));
        }
        Ok(WorthQueryApplicationDisclosed::Disclosed(Some(projected)))
    }

    pub fn disclosed_optional<Slot, Relation, From, To, Direction>(
        &self,
        selector: ApplicationQueryResultRelationRef<
            Query,
            Slot,
            Schema,
            Relation,
            From,
            To,
            Direction,
            OptionalOneResult,
        >,
    ) -> Result<
        WorthQueryApplicationDisclosed<
            Option<WorthQueryApplicationProjectionRow<'_, Schema, Query>>,
        >,
        WorthQueryApplicationProjectionDenial,
    >
    where
        Direction: ApplicationQueryResultTraversal,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        self.disclosed_relation(&selector).and_then(|disclosure| {
            disclosure.map(|relation| match relation.rows() {
                [] => Ok(None),
                [row] => Ok(Some(self.related(row))),
                _ => Err(relation_cardinality_denial(relation)),
            })
        })
    }

    pub fn disclosed_one<Slot, Relation, From, To, Direction>(
        &self,
        selector: ApplicationQueryResultRelationRef<
            Query,
            Slot,
            Schema,
            Relation,
            From,
            To,
            Direction,
            ExactlyOneResult,
        >,
    ) -> Result<
        WorthQueryApplicationDisclosed<WorthQueryApplicationProjectionRow<'_, Schema, Query>>,
        WorthQueryApplicationProjectionDenial,
    >
    where
        Direction: ApplicationQueryResultTraversal,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        self.disclosed_relation(&selector).and_then(|disclosure| {
            disclosure.map(|relation| match relation.rows() {
                [row] => Ok(self.related(row)),
                _ => Err(relation_cardinality_denial(relation)),
            })
        })
    }

    pub fn disclosed_many<Slot, Relation, From, To, Direction>(
        &self,
        selector: ApplicationQueryResultRelationRef<
            Query,
            Slot,
            Schema,
            Relation,
            From,
            To,
            Direction,
            ManyResults,
        >,
    ) -> Result<
        WorthQueryApplicationDisclosed<WorthQueryApplicationProjectionRows<'_, Schema, Query>>,
        WorthQueryApplicationProjectionDenial,
    >
    where
        Direction: ApplicationQueryResultTraversal,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        self.disclosed_relation(&selector).and_then(|disclosure| {
            disclosure.map(|relation| {
                Ok(WorthQueryApplicationProjectionRows {
                    rows: relation.rows(),
                    disclosure_parent: self.node,
                    governance: self.governance,
                    decode: self.decode,
                    names: self.names,
                    _marker: std::marker::PhantomData,
                })
            })
        })
    }

    pub(crate) fn disclosed_relation<Slot, Relation, From, To, Direction, Cardinality>(
        &self,
        selector: &ApplicationQueryResultRelationRef<
            Query,
            Slot,
            Schema,
            Relation,
            From,
            To,
            Direction,
            Cardinality,
        >,
    ) -> Result<
        WorthQueryApplicationDisclosed<&WorthQueryApplicationProjectedRelation>,
        WorthQueryApplicationProjectionDenial,
    >
    where
        Direction: ApplicationQueryResultTraversal,
        Cardinality: ApplicationQueryResultRelationCardinality,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        let slot = selector.slot_key();
        if let Some(omission) = self.omission(&slot) {
            return Ok(WorthQueryApplicationDisclosed::Omitted(omission));
        }
        if !self.governance.is_disclosed(&slot) {
            return Err(projection_denial(
                WorthQueryApplicationProjectionDenialKind::RelationContractMismatch,
                selector.slot_type(),
            ));
        }
        let projected = self.node.relation(selector.slot_type()).ok_or_else(|| {
            projection_denial(
                WorthQueryApplicationProjectionDenialKind::RelationNotProjected,
                selector.slot_type(),
            )
        })?;
        if projected.matches(selector) {
            Ok(WorthQueryApplicationDisclosed::Disclosed(projected))
        } else {
            Err(projection_denial(
                WorthQueryApplicationProjectionDenialKind::RelationContractMismatch,
                projected.result_path(),
            ))
        }
    }

    pub fn omission(
        &self,
        slot: &worth_query_declaration::facade::application_query::ApplicationQueryResultSlotKey,
    ) -> Option<WorthQueryApplicationOmission> {
        WorthQueryApplicationOmission::lookup(self.governance, slot)
    }
}

impl<Value> WorthQueryApplicationDisclosed<Value> {
    fn map<Output>(
        self,
        disclosed: impl FnOnce(Value) -> Result<Output, WorthQueryApplicationProjectionDenial>,
    ) -> Result<WorthQueryApplicationDisclosed<Output>, WorthQueryApplicationProjectionDenial> {
        match self {
            Self::Disclosed(value) => {
                disclosed(value).map(WorthQueryApplicationDisclosed::Disclosed)
            }
            Self::Omitted(omission) => Ok(WorthQueryApplicationDisclosed::Omitted(omission)),
        }
    }
}

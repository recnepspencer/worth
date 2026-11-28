//! Validation and sealing of an aggregate projection plan.

use worth_foundational::facade::AspectFieldLocator;
use worth_query_installation::facade::{
    ApplicationRelationRef, ApplicationSchema, ApplicationSignedAggregateValueBinding,
};
use worth_relational::facade::{
    identity::{EntityId, KindId},
    indexes::DerivedIndexId,
};

use super::super::{
    WorthQueryApplicationInvariantProjectionReader, WorthQueryInvariantEntityIdentity,
};
use super::{denial, WorthQueryInvariantAggregateDenial, WorthQueryInvariantAggregateDenialKind};

/// A layout-checked, runtime-local aggregate request.
///
/// Fields are private to this transition owner. Downstream phases may inspect
/// the sealed meaning through accessors but cannot assemble a substitute plan.
#[derive(Debug)]
pub struct ValidatedAggregatePlan {
    relation: KindId,
    source: KindId,
    locator: AspectFieldLocator,
    index: Option<DerivedIndexId>,
    target: EntityId,
    relation_member: String,
    field_member: String,
}

impl ValidatedAggregatePlan {
    pub fn validate<Schema, Relation, From, To, Aspect, Field, Value>(
        reader: &WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        field: Field,
        target: &WorthQueryInvariantEntityIdentity<Schema, To>,
    ) -> Result<Self, WorthQueryInvariantAggregateDenial>
    where
        Schema: ApplicationSchema,
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = From,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::Binding: ApplicationSignedAggregateValueBinding,
    {
        let relation_layout = installed_relation(reader, relation.name())?;
        let source_kind = installed_source_kind(reader, field.entity(), field.field())?;
        let field_locator =
            installed_field_locator(reader, field.entity(), field.aspect(), field.field())?;
        if relation_layout.from != source_kind
            || relation_layout.to != target.kind
            || !reader.identity_is_local(target, relation.to())
        {
            return Err(denial(
                WorthQueryInvariantAggregateDenialKind::ForeignIdentity,
                relation.name(),
            ));
        }
        Ok(Self {
            relation: relation_layout.kind,
            source: source_kind,
            index: reader
                .layout
                .incoming_sum_index(relation_layout.kind, &field_locator),
            locator: field_locator,
            target: target.entity_id,
            relation_member: relation.name().to_owned(),
            field_member: field.field().to_owned(),
        })
    }

    pub const fn relation_kind(&self) -> KindId {
        self.relation
    }

    pub const fn source_kind(&self) -> KindId {
        self.source
    }

    pub const fn locator(&self) -> &AspectFieldLocator {
        &self.locator
    }

    pub const fn index(&self) -> Option<DerivedIndexId> {
        self.index
    }

    pub const fn target(&self) -> EntityId {
        self.target
    }

    pub fn relation_member(&self) -> &str {
        &self.relation_member
    }

    pub fn field_member(&self) -> &str {
        &self.field_member
    }
}

fn installed_relation<Schema>(
    reader: &WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
    relation: &str,
) -> Result<
    crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryRelationLayout,
    WorthQueryInvariantAggregateDenial,
> {
    reader.layout.relation(relation).cloned().ok_or_else(|| {
        denial(
            WorthQueryInvariantAggregateDenialKind::RelationNotInstalled,
            relation,
        )
    })
}

fn installed_source_kind<Schema>(
    reader: &WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
    entity: &str,
    field: &str,
) -> Result<KindId, WorthQueryInvariantAggregateDenial> {
    reader.layout.entity_kind(entity).ok_or_else(|| {
        denial(
            WorthQueryInvariantAggregateDenialKind::FieldNotInstalled,
            field,
        )
    })
}

fn installed_field_locator<Schema>(
    reader: &WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
    entity: &str,
    aspect: &str,
    field: &str,
) -> Result<worth_foundational::facade::AspectFieldLocator, WorthQueryInvariantAggregateDenial> {
    reader
        .layout
        .field_locator(entity, aspect, field)
        .cloned()
        .ok_or_else(|| {
            denial(
                WorthQueryInvariantAggregateDenialKind::FieldNotInstalled,
                field,
            )
        })
}

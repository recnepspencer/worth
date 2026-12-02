use std::marker::PhantomData;

use worth_query_declaration::facade::application_schema::ApplicationInvariantScopeTarget as Target;
use worth_query_declaration::facade::application_schema::ApplicationSchemaBindingIdentity;
mod derived_relation;
mod managed_index;

/// Why an invariant cannot bind a component roster at installation.
#[derive(Debug, Eq, PartialEq)]
pub enum WorthQueryInvariantComponentSetBindingDenial {
    UnknownSet,
    UnknownMemberDomain,
    MemberMismatch,
    UnknownCarrier,
    UncoveredTarget(Target),
}

impl std::fmt::Display for WorthQueryInvariantComponentSetBindingDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use WorthQueryInvariantComponentSetBindingDenial::*;
        let reason = match self {
            UnknownSet => "the component set is not installed",
            UnknownMemberDomain => "the member domain is not installed",
            MemberMismatch => "the member domain does not match the installed set",
            UnknownCarrier => "a carrier kind has no installed entity",
            UncoveredTarget(Target::Entity(name)) | UncoveredTarget(Target::Relation(name)) => {
                return write!(output, "{name} requires invariant reads and applicability");
            }
        };
        output.write_str(reason)
    }
}

impl std::error::Error for WorthQueryInvariantComponentSetBindingDenial {}

/// Borrowed, application-only view used while lowering one invariant factory.
pub struct WorthQueryApplicationInvariantSchemaResolver<'layout, Schema> {
    pub(crate) _schema: PhantomData<fn() -> Schema>,
    pub(crate) layout: &'layout super::super::schema_layout::WorthQueryPrimaryGraphLayout,
    pub(crate) descriptor: &'layout worth_query_installation::facade::WorthQueryInstalledApplicationInvariantDescriptor,
    pub(crate) binding_identity: ApplicationSchemaBindingIdentity,
}

impl<Schema> WorthQueryApplicationInvariantSchemaResolver<'_, Schema> {
    /// Resolves one declared entity kind for typed invariant access.
    pub fn typed_entity<Entity>(
        &self,
        entity: worth_query_declaration::facade::application_schema::ApplicationEntityRef<
            Schema,
            Entity,
        >,
    ) -> Option<
        super::super::application_invariant::WorthQueryApplicationInvariantEntityBinding<
            Schema,
            Entity,
        >,
    > {
        self.layout.entity_kind(entity.name()).map(|entity_kind| {
            super::super::application_invariant::WorthQueryApplicationInvariantEntityBinding {
                binding_identity: self.binding_identity.clone(),
                entity_kind,
                _marker: PhantomData,
            }
        })
    }

    /// Resolve a component set only when both declared reads and applicability
    /// cover its member kind and every physical coupling relation. This includes
    /// create/delete scheduling when an earlier complete census was empty.
    pub fn typed_component_set<Set, Entity, Space>(
        &self,
        set: worth_query_declaration::facade::application_schema::ApplicationComponentSetRef<
            Schema,
            Set,
            Entity,
            Space,
        >,
    ) -> Result<
        super::super::application_invariant::WorthQueryApplicationInvariantComponentSetBinding<
            Schema,
            Set,
            Entity,
            Space,
        >,
        WorthQueryInvariantComponentSetBindingDenial,
    > {
        use WorthQueryInvariantComponentSetBindingDenial as Denial;
        let layout = self
            .layout
            .component_set(set.name())
            .ok_or(Denial::UnknownSet)?;
        let member_domain = self
            .layout
            .member_binding(set.member_selector())
            .ok_or(Denial::UnknownMemberDomain)?;
        let member_kind = match &member_domain {
            super::super::schema_layout::MemberDomainBinding::Entity(kind) => *kind,
            super::super::schema_layout::MemberDomainBinding::Projected(domain) => {
                domain.parts().carrier
            }
        };
        if layout.member.as_ref() != set.member() || member_kind != layout.member_kind {
            return Err(Denial::MemberMismatch);
        }
        let require_coverage = |target: Target| {
            if self.descriptor.read_closure().contains(&target)
                && self.descriptor.applicability().contains(&target)
            {
                Ok(())
            } else {
                Err(Denial::UncoveredTarget(target))
            }
        };
        let require_entity = |kind| {
            let name = self
                .layout
                .entity_name(kind)
                .ok_or(Denial::UnknownCarrier)?;
            require_coverage(Target::Entity(name.to_owned()))
        };
        require_entity(member_kind)?;
        for (name, _) in &*layout.sources {
            require_coverage(Target::Relation(name.to_string()))?;
        }
        for (name, _) in &*layout.carriers {
            require_coverage(Target::Entity(name.to_string()))?;
        }
        if let Some(source) = &layout.source {
            for (_, from, to) in source.physical_sources() {
                require_entity(*from)?;
                require_entity(*to)?;
            }
        }
        Ok(super::super::application_invariant::WorthQueryApplicationInvariantComponentSetBinding {
            binding_identity: self.binding_identity.clone(),
            definition: layout.definition, member_kind: layout.member_kind,
            member_domain, source: layout.source.clone(),
            sources: layout.sources.clone(), _marker: PhantomData,
        })
    }

    pub fn typed_relation<Relation, From, To>(
        &self,
        relation: worth_query_declaration::facade::application_schema::ApplicationRelationRef<
            Schema,
            Relation,
            From,
            To,
        >,
    ) -> Option<
        super::super::application_invariant::WorthQueryApplicationInvariantRelationBinding<
            Schema,
            Relation,
            From,
            To,
        >,
    > {
        let layout = self.layout.relation(relation.name())?;
        if self.layout.entity_kind(relation.from()) != Some(layout.from)
            || self.layout.entity_kind(relation.to()) != Some(layout.to)
        {
            return None;
        }
        Some(
            super::super::application_invariant::WorthQueryApplicationInvariantRelationBinding {
                binding_identity: self.binding_identity.clone(),
                relation_kind: layout.kind,
                from_kind: layout.from,
                to_kind: layout.to,
                orbit: layout.orbit,
                _marker: PhantomData,
            },
        )
    }

    /// Resolves the signed sum of `field` over the sources each related to one
    /// target through `relation` alone, read with the view's
    /// `summarize_exclusive_incoming`. Absent where either is not installed.
    pub fn typed_incoming_sum<Relation, From, To, Field>(
        &self,
        relation: worth_query_declaration::facade::application_schema::ApplicationRelationRef<
            Schema,
            Relation,
            From,
            To,
        >,
        field: Field,
    ) -> Option<
        super::super::application_invariant::WorthQueryApplicationInvariantIncomingSumBinding<
            Schema,
            Relation,
            From,
            To,
            Field::Value,
        >,
    >
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = From,
        >,
        Field::Binding:
            worth_query_declaration::facade::application_schema::ApplicationSignedAggregateValueBinding,
{
        use worth_query_declaration::facade::application_schema::ApplicationSignedAggregateValueBinding as Signed;
        let relation = self.typed_relation(relation)?;
        let field = self.typed_field(field)?;
        (relation.from_kind == field.entity_kind).then_some(
            super::super::application_invariant::WorthQueryApplicationInvariantIncomingSumBinding {
                relation,
                field,
                decode_sum: <Field::Binding as Signed>::decode_aggregate,
            },
        )
    }

    pub fn typed_field<Field>(
        &self,
        field: Field,
    ) -> Option<
        super::super::application_invariant::WorthQueryApplicationInvariantFieldBinding<
            Schema,
            Field::Entity,
            Field::Value,
        >,
    >
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection,
    {
        let metadata = self.layout.record_selection(field).ok()?;
        let layout = self
            .layout
            .field(field.entity(), field.aspect(), field.field())?;
        let aspect_absence = self
            .layout
            .aspect_contract(field.entity(), layout.locator.aspect().aspect_key())?
            .absence();
        Some(
            super::super::application_invariant::WorthQueryApplicationInvariantFieldBinding {
                binding_identity: self.binding_identity.clone(),
                entity_kind: layout.entity_kind,
                locator: layout.locator.clone(),
                aspect_absence,
                presence: metadata.presence(),
                decode: <Field::Binding as worth_query_declaration::facade::application_schema::ApplicationReadableScalarValueBinding>::decode_admitted,
                _marker: PhantomData,
            },
        )
    }
}

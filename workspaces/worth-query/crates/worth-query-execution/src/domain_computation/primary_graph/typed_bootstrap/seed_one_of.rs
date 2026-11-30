//! A seeded one-of writes its whole case row through the fragment encoder.
use super::{invalid_seed, WorthQueryApplicationEntitySeed};
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::{
    WorthQueryPrimaryGraphInstallationDenial as Denial,
    WorthQueryPrimaryGraphInstallationDenialKind as Kind,
};
use crate::equality_type_id::EqualityTypeId;
use std::any::TypeId;
use std::collections::BTreeMap;
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_query_declaration::facade::application_schema::fragment::{
    Aspect, AspectDefinition, DeclaredOneOf, EncodedRecord, Entity as FragmentEntity, Fragment,
    FragmentCatalog, FragmentDefinition, In, OneOfCaseVisitor, Record, RecordRefusal,
    RecordRefusalKind, WorthQueryOneOfValue,
};
use worth_query_execution_attempt::facade::primary_graph::application_attempt::effect_program::fragment::prepare_fields;

impl<Schema, Entity> WorthQueryApplicationEntitySeed<Schema, Entity> {
    /// Seeds `value`'s case: its fields and the row presence a field-less case
    /// is stored as. The group comes from the value's own type.
    ///
    /// `bind_entity` refuses a group the seed writes more than once, a group
    /// the schema does not install, and a case that references Store content.
    pub fn one_of<F, V, EntityWitness, GroupWitness>(mut self, value: &V) -> Self
    where
        F: Fragment,
        Entity: FragmentEntity,
        V: WorthQueryOneOfValue<F, Entity>,
        V::Group: In<F::Members, (EntityWitness, GroupWitness), (F, Entity)>,
    {
        self.cases.push(value.visit_case(CaseTarget {
            group_name: V::Group::NAME,
            entity: EqualityTypeId::of::<Entity>().into_external(),
            group: EqualityTypeId::of::<V::Group>().into_external(),
        }));
        self
    }
}

/// One case, encoded when it was authored and bound to the installed group.
pub(super) struct SeedCase {
    fragment: fn(&FragmentCatalog) -> Option<&FragmentDefinition>,
    target: CaseTarget,
    case: TypeId,
    row: EncodedRecord,
}

struct CaseTarget {
    group_name: &'static str,
    entity: TypeId,
    group: TypeId,
}

impl<F: Fragment> OneOfCaseVisitor<F> for CaseTarget {
    type Output = SeedCase;

    fn case<A: Aspect>(self, row: &A::Row) -> SeedCase
    where
        F::Bindings: Record<A::Row>,
    {
        SeedCase {
            fragment: FragmentCatalog::fragment_type::<F>,
            target: self,
            case: EqualityTypeId::of::<A>().into_external(),
            row: EncodedRecord::of::<F::Bindings, A::Row>(row),
        }
    }
}

impl SeedCase {
    /// Adds the case's columns to an entity's seeded `fields`, or refuses
    /// before the seed is admitted.
    pub(super) fn bind(
        self,
        layout: &WorthQueryPrimaryGraphLayout,
        entity: &str,
        fields: &mut BTreeMap<AspectFieldLocator, AspectValue>,
    ) -> Result<(), Denial> {
        let name = self.target.group_name;
        let fragment = layout
            .fragment_selection(name, self.fragment)
            .map_err(|denial| invalid_seed(denial.into_subject()))?;
        let group = fragment
            .group_by_identity(self.target.entity, self.target.group)
            .ok_or_else(|| invalid_seed(name))?;
        let mut selected = None;
        for case in group.cases() {
            let aspect = fragment
                .case_aspect_by_identity(self.target.entity, case)
                .filter(|aspect| aspect.entity() == entity)
                .ok_or_else(|| invalid_seed(name))?;
            if fields
                .keys()
                .any(|field| field.aspect().aspect_key().as_str() == aspect.name())
            {
                return Err(Denial::new(Kind::ConflictingSeedCase, name));
            }
            if case.marker() == self.case {
                selected = Some(aspect);
            }
        }
        // A value must not present a case outside its own group.
        let selected = selected.ok_or_else(|| invalid_seed(name))?;
        let encoded = selected
            .admit_encoded(self.row)
            .map_err(|refusal| refused_row(selected, &refusal))?;
        let prepared =
            prepare_fields(selected, encoded).map_err(|denial| invalid_seed(denial.subject()))?;
        for (field, value) in prepared {
            let Some(value) = value else { continue };
            if field.content_format().is_some() {
                return Err(Denial::new(Kind::SeedContentUnsupported, field.path()));
            }
            let locus = field.recipe().locus();
            let locator = layout
                .field_locator(locus.entity(), locus.aspect(), locus.field())
                .ok_or_else(|| invalid_seed(field.path()))?;
            fields.insert(locator.clone(), value);
        }
        Ok(())
    }
}

fn refused_row(selected: &AspectDefinition, refusal: &RecordRefusal) -> Denial {
    let field = selected
        .fields()
        .iter()
        .find(|field| field.path() == refusal.path());
    match (refusal.kind(), field) {
        (RecordRefusalKind::Encode(cause), Some(field)) => {
            invalid_seed("typed bootstrap case value failed validation")
                .with_field_encoding_denial(field.recipe().locus().clone(), cause.clone())
        }
        _ => invalid_seed(refusal.path()),
    }
}

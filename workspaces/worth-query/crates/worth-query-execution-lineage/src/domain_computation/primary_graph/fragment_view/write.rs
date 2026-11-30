//! Checked record encoding precedes native candidate effect authoring.

use super::{CandidateEntity, FragmentDenial, ObservedTarget, View, Writing};
use std::marker::PhantomData;
use worth_query_declaration::facade::application_schema::fragment::{
    Aspect, AspectDefinition, BindingSet, Entity, EntityEdit, Fragment, FragmentDefinition, In,
    Record, Relation,
};

mod content;
mod one_of;

impl<F: Fragment> View<'_, F, Writing<'_>> {
    pub fn target<E>(
        &self,
        target: &ObservedTarget<E>,
    ) -> Result<CandidateEntity<E>, FragmentDenial>
    where
        E: Entity,
    {
        Ok(CandidateEntity {
            erased: self.access.port.target(&target.erased)?,
            marker: PhantomData,
        })
    }

    #[inline(always)]
    pub fn create<E, Witness>(
        &mut self,
        _: E,
        key: &str,
    ) -> Result<CandidateEntity<E>, FragmentDenial>
    where
        E: Entity + In<F::Members, Witness, F>,
    {
        let name = self
            .definition
            .entity::<E>()
            .ok_or(FragmentDenial::MemberNotInstalled {
                entity: E::NAME,
                member: E::NAME,
            })?;
        Ok(CandidateEntity {
            erased: self.access.port.create(name, key)?,
            marker: PhantomData,
        })
    }

    /// Replaces the complete row. After creation, a row containing a key or
    /// read-only column requires [Self::apply_edit] for updates.
    #[inline(always)]
    pub fn write<E, A, EntityWitness, AspectWitness>(
        &mut self,
        target: &CandidateEntity<E>,
        _: A,
        value: &A::Row,
        _work: &mut <F::Bindings as BindingSet>::Work<'_>,
    ) -> Result<(), FragmentDenial>
    where
        E: Entity,
        A: Aspect + In<F::Members, (EntityWitness, AspectWitness), (F, E)>,
        F::Bindings: Record<A::Row>,
    {
        self.write_row::<E, A>(target, value)
    }

    fn write_row<E, A>(
        &mut self,
        target: &CandidateEntity<E>,
        value: &A::Row,
    ) -> Result<(), FragmentDenial>
    where
        E: Entity,
        A: Aspect,
        F::Bindings: Record<A::Row>,
    {
        let definition = installed_aspect::<E, A>(self.definition)?;
        if target.erased.created_effect.is_none()
            && let Some(field) = definition.fields().iter().find(|field| !field.writable())
        {
            return Err(FragmentDenial::ReadOnly {
                path: field.path().to_owned(),
            });
        }
        let encoded = definition.encode::<F::Bindings, A::Row>(value)?;
        write_record(
            self.access.port,
            self.definition,
            &target.erased,
            (
                crate::equality_type_id::EqualityTypeId::of::<E>().into_external(),
                crate::equality_type_id::EqualityTypeId::of::<A>().into_external(),
                E::NAME,
            ),
            definition,
            encoded,
        )
    }

    /// Updates an existing row using only the selected columns.
    /// An optional record can be replaced as a unit. Use a whole-row write
    /// to initialize a new entity. Editing an exclusive case the entity does
    /// not hold refuses with `MissingAspect`; `write_one_of` switches cases.
    pub fn apply_edit<E, A, EntityWitness, AspectWitness>(
        &mut self,
        target: &CandidateEntity<E>,
        _: A,
        edit: EntityEdit<F, E, A>,
    ) -> Result<(), FragmentDenial>
    where
        E: Entity,
        A: Aspect + In<F::Members, (EntityWitness, AspectWitness), (F, E)>,
    {
        let definition = installed_aspect::<E, A>(self.definition)?;
        let (scalar, records) = edit.into_changes();
        let mut changes = scalar.map(|(column, value)| {
            let field = self.definition.selected_column(column).ok_or_else(|| FragmentDenial::InvalidField {
                path: column.field().to_owned(),
            })?;
            if !field.writable() {
                return Err(FragmentDenial::ReadOnly { path: field.path().to_owned() });
            }
            if field.within_optional_record()
                || (value.is_none()
                && field.presence() != worth_query_declaration::facade::application_schema::ApplicationFieldPresence::Optional)
            {
                return Err(FragmentDenial::InvalidField { path: field.path().to_owned() });
            }
            Ok((field, value))
        }).collect::<Result<Vec<_>, _>>()?;
        for record in records {
            for (field, value) in record.resolve(definition)? {
                if !field.writable() {
                    return Err(FragmentDenial::ReadOnly {
                        path: field.path().to_owned(),
                    });
                }
                changes.push((field, value));
            }
        }
        self.access.port.edit(&target.erased, definition, changes)
    }

    #[inline(always)]
    pub fn link<E, R, EntityWitness, RelationWitness>(
        &mut self,
        from: &CandidateEntity<E>,
        _: R,
        to: &CandidateEntity<R::To>,
    ) -> Result<(), FragmentDenial>
    where
        E: Entity,
        R: Relation + In<F::Members, (EntityWitness, RelationWitness), (F, E)>,
    {
        let definition =
            self.definition
                .relation::<E, R>()
                .ok_or(FragmentDenial::MemberNotInstalled {
                    entity: E::NAME,
                    member: R::NAME,
                })?;
        self.access.port.link(&from.erased, definition, &to.erased)
    }

    /// Removes the observed edge between two existing endpoints. The operation
    /// must declare `unlinks` and have read the relation.
    #[inline(always)]
    pub fn unlink<E, R, EntityWitness, RelationWitness>(
        &mut self,
        from: &CandidateEntity<E>,
        _: R,
        to: &CandidateEntity<R::To>,
    ) -> Result<(), FragmentDenial>
    where
        E: Entity,
        R: Relation + In<F::Members, (EntityWitness, RelationWitness), (F, E)>,
    {
        let definition =
            self.definition
                .relation::<E, R>()
                .ok_or(FragmentDenial::MemberNotInstalled {
                    entity: E::NAME,
                    member: R::NAME,
                })?;
        self.access
            .port
            .unlink(&from.erased, definition, &to.erased)
    }

    /// Retires an existing entity. The operation must declare `deletes`, and
    /// its decision must have observed the entity (`View::observe`).
    #[inline(always)]
    pub fn delete<E, Witness>(&mut self, target: &CandidateEntity<E>) -> Result<(), FragmentDenial>
    where
        E: Entity + In<F::Members, Witness, F>,
    {
        let name = self
            .definition
            .entity::<E>()
            .ok_or(FragmentDenial::MemberNotInstalled {
                entity: E::NAME,
                member: E::NAME,
            })?;
        self.access.port.delete(&target.erased, name)
    }

    /// Removes an optional aspect as a unit. The operation must declare
    /// `removes` and have read every column. A required aspect, and the last
    /// case of a required one-of, refuse.
    #[inline(always)]
    pub fn remove_aspect<E, A, EntityWitness, AspectWitness>(
        &mut self,
        target: &CandidateEntity<E>,
        _: A,
    ) -> Result<(), FragmentDenial>
    where
        E: Entity,
        A: Aspect + In<F::Members, (EntityWitness, AspectWitness), (F, E)>,
    {
        let definition = installed_aspect::<E, A>(self.definition)?;
        self.access.port.remove_aspect(&target.erased, definition)
    }
}

fn installed_aspect<E: Entity, A: Aspect>(
    fragment: &FragmentDefinition,
) -> Result<&AspectDefinition, FragmentDenial> {
    let entity = crate::equality_type_id::EqualityTypeId::of::<E>().into_external();
    let aspect = crate::equality_type_id::EqualityTypeId::of::<A>().into_external();
    fragment
        .aspect_by_identity(entity, aspect)
        .ok_or(FragmentDenial::MemberNotInstalled {
            entity: E::NAME,
            member: A::NAME,
        })
}

fn write_record(
    port: &mut dyn super::WritePort,
    fragment: &worth_query_declaration::facade::application_schema::fragment::FragmentDefinition,
    target: &super::ErasedCandidate,
    member: (std::any::TypeId, std::any::TypeId, &'static str),
    definition: &worth_query_declaration::facade::application_schema::fragment::AspectDefinition,
    encoded: std::collections::BTreeMap<String, worth_foundational::facade::AspectValue>,
) -> Result<(), FragmentDenial> {
    if let Some(group) = fragment.case_group_by_identity(member.0, member.1) {
        let cases = group
            .cases()
            .iter()
            .map(|case| {
                fragment.case_aspect_by_identity(member.0, case).ok_or(
                    FragmentDenial::MemberNotInstalled {
                        entity: member.2,
                        member: case.name(),
                    },
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        return port.case_record(target, definition, group, &cases, encoded);
    }
    port.record(target, definition, encoded)
}

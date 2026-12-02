//! A whole one-of value is one atomic case transition of its own group.
use super::super::{CandidateEntity, FragmentDenial, View, Writing};
use worth_query_declaration::facade::application_schema::fragment::{
    Aspect, BindingSet, DeclaredOneOf, Entity, Fragment, GroupDefinition, In, OneOfCaseVisitor,
    Record, WorthQueryOneOfValue,
};

impl<F: Fragment> View<'_, F, Writing<'_>> {
    /// Replaces the entity's active case with `value`'s case, clearing every
    /// sibling in the same step. The group comes from the value's own type.
    ///
    /// On an existing entity the operation must declare `writes_one_of` (or
    /// the equivalent per-case access) and have read the whole group.
    #[inline(always)]
    pub fn write_one_of<E, V, EntityWitness, GroupWitness>(
        &mut self,
        target: &CandidateEntity<E>,
        value: &V,
        _work: &mut <F::Bindings as BindingSet>::Work<'_>,
    ) -> Result<(), FragmentDenial>
    where
        E: Entity,
        V: WorthQueryOneOfValue<F, E>,
        V::Group: In<F::Members, (EntityWitness, GroupWitness), (F, E)>,
    {
        let group =
            self.definition
                .group::<E, V::Group>()
                .ok_or(FragmentDenial::MemberNotInstalled {
                    entity: E::NAME,
                    member: V::Group::NAME,
                })?;
        value.visit_case(CaseWrite {
            view: self,
            target,
            group,
        })
    }
}

struct CaseWrite<'call, 'view, 'access, F: Fragment, E> {
    view: &'call mut View<'view, F, Writing<'access>>,
    target: &'call CandidateEntity<E>,
    group: &'call GroupDefinition,
}

impl<F: Fragment, E: Entity> OneOfCaseVisitor<F> for CaseWrite<'_, '_, '_, F, E> {
    type Output = Result<(), FragmentDenial>;

    fn case<A: Aspect>(self, row: &A::Row) -> Self::Output
    where
        F::Bindings: Record<A::Row>,
    {
        // The group proved membership; its case must belong to that group so
        // a value cannot route around the sibling-clearing transition.
        if !self.group.contains::<A>() {
            return Err(FragmentDenial::MemberNotInstalled {
                entity: E::NAME,
                member: A::NAME,
            });
        }
        self.view
            .write_case_row::<E, A>(self.target, self.group, row)
    }
}

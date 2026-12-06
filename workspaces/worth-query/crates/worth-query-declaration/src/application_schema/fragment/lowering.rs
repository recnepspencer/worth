//! Tuple traversal extracts typed facts; concrete emission owns flat schema meaning.

use super::super::{
    ApplicationSchemaDeclarationBuilder as Builder, ApplicationSchemaDeclarationDenial as Denial,
};
use super::declaration::{Aspect, Entity, Fragment, Registration};
use super::identity::Names;
use super::record::{Record, Shape};
use super::truth_requirements::{EntityMember, NestedFragment};
use std::marker::PhantomData;

mod aspect;
mod contribution;
mod extension;
mod relation_payload;

#[doc(hidden)]
#[derive(Default)]
pub struct Lowering {
    names: Names,
    extension_identity_paths: std::collections::BTreeMap<String, String>,
    entity_paths: std::collections::BTreeMap<String, String>,
    units: std::collections::BTreeSet<String>,
    content_formats: std::collections::BTreeSet<(std::any::TypeId, [u8; 32])>,
    registrations: std::collections::BTreeSet<(String, std::any::TypeId)>,
    contributions: std::collections::BTreeSet<
        crate::application_schema::ApplicationSchemaContributionIdentity,
    >,
}

impl Lowering {
    pub(super) fn root(name: &str) -> Result<Self, Denial> {
        let mut state = Self::default();
        state.names.insert(name)?;
        Ok(state)
    }
}

#[doc(hidden)]
pub struct EntityWitness<A, R>(PhantomData<(A, R)>);
#[doc(hidden)]
pub struct FragmentWitness<M>(PhantomData<M>);
#[doc(hidden)]
pub struct RegistrationWitness;
#[doc(hidden)]
pub struct NestedWitness<W>(PhantomData<W>);
#[doc(hidden)]
pub struct RequiredWitness;
#[doc(hidden)]
pub struct OptionalWitness;

#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "member `{Self}` cannot be declared in schema `{Schema}`",
    note = "implement the member's schema requirements (including its schema binding trait) for `{Schema}`"
)]
pub trait FragmentMember<Schema, Set, Witness> {
    type TruthRequirements;

    fn lower(
        builder: Builder<Schema>,
        prefix: &str,
        state: &mut Lowering,
    ) -> Result<Builder<Schema>, Denial>;
    fn lower_extensions(
        builder: Builder<Schema>,
        _: &str,
        _: &mut Lowering,
    ) -> Result<Builder<Schema>, Denial> {
        Ok(builder)
    }
    fn visit_compensating_action<Visitor>(
        source: std::any::TypeId,
        visitor: Visitor,
    ) -> Result<Visitor::Output, Visitor>
    where
        Schema: crate::application_schema::ApplicationSchema,
        Visitor: crate::application_aftermath::ApplicationCorrectionVisitor<Schema>,
    {
        let _ = source;
        Err(visitor)
    }
}

impl<S, Set, E, A, R> FragmentMember<S, Set, EntityWitness<A, R>> for E
where
    E: Entity,
    E::Aspects: AspectMembers<S, Set, A>,
    E::Relations: RelationMembers<S, Set, R>,
{
    type TruthRequirements = (
        EntityMember<E>,
        <E::Relations as RelationMembers<S, Set, R>>::TruthRequirements,
    );

    fn lower(
        mut builder: Builder<S>,
        prefix: &str,
        state: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        let path = format!("{prefix}.{}", E::NAME);
        state.names.insert(&path)?;
        state.entity_paths.insert(E::NAME.to_owned(), path.clone());
        builder
            .member_provenance
            .fragments
            .catalog
            .entity::<E>(&path)?;
        builder.member_provenance.register_entity::<E>(E::NAME);
        builder.push_member_in_place(super::super::ApplicationSchemaMember::Entity {
            entity: E::NAME.to_owned(),
        });
        let builder =
            <E::Aspects as AspectMembers<S, Set, A>>::lower(builder, &path, E::NAME, state)?;
        <E::Relations as RelationMembers<S, Set, R>>::lower(builder, &path, E::NAME, state)
    }
}

impl<S, Set, F, W> FragmentMember<S, Set, FragmentWitness<W>> for F
where
    F: Fragment,
    F::Members: FragmentMembers<S, F::Bindings, W>,
{
    type TruthRequirements = (
        NestedFragment<F>,
        <F::Members as FragmentMembers<S, F::Bindings, W>>::TruthRequirements,
    );

    fn lower(
        mut builder: Builder<S>,
        prefix: &str,
        state: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        super::super::identifier_validation::validate_simple_identifier(F::NAME)?;
        let path = format!("{prefix}.{}", F::NAME);
        state.names.insert(&path)?;
        builder
            .member_provenance
            .fragments
            .catalog
            .register::<F>(&path)?;
        <F::Members as FragmentMembers<S, F::Bindings, W>>::lower(builder, &path, state)
    }
    fn lower_extensions(
        builder: Builder<S>,
        prefix: &str,
        state: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        <F::Members as FragmentMembers<S, F::Bindings, W>>::lower_extensions(
            builder,
            &format!("{prefix}.{}", F::NAME),
            state,
        )
    }
    fn visit_compensating_action<Visitor>(
        source: std::any::TypeId,
        visitor: Visitor,
    ) -> Result<Visitor::Output, Visitor>
    where
        S: crate::application_schema::ApplicationSchema,
        Visitor: crate::application_aftermath::ApplicationCorrectionVisitor<S>,
    {
        <F::Members as FragmentMembers<S, F::Bindings, W>>::visit_compensating_action(
            source, visitor,
        )
    }
}

impl<S, Set, T: Registration<S>> FragmentMember<S, Set, RegistrationWitness> for T {
    type TruthRequirements = ();

    fn lower(
        builder: Builder<S>,
        prefix: &str,
        state: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        if !state
            .registrations
            .insert((prefix.to_owned(), std::any::TypeId::of::<T>()))
        {
            return Err(Denial::DuplicateFragmentMember {
                path: format!("{prefix}.{}", std::any::type_name::<T>()),
            });
        }
        T::register(builder)
    }
}

#[doc(hidden)]
pub trait AspectMember<Schema, Set, Witness> {
    fn lower(
        builder: Builder<Schema>,
        prefix: &str,
        entity: &str,
        state: &mut Lowering,
    ) -> Result<Builder<Schema>, Denial>;
}

impl<S, Set, A> AspectMember<S, Set, RequiredWitness> for A
where
    A: Aspect,
    Set: Record<A::Row>,
{
    fn lower(
        builder: Builder<S>,
        prefix: &str,
        entity: &str,
        state: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        lower_aspect::<S, Set, A>(builder, prefix, entity, false, None, state)
    }
}

impl<S, Set, A> AspectMember<S, Set, OptionalWitness> for Option<A>
where
    A: Aspect,
    Set: Record<A::Row>,
{
    fn lower(
        builder: Builder<S>,
        prefix: &str,
        entity: &str,
        state: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        lower_aspect::<S, Set, A>(builder, prefix, entity, true, None, state)
    }
}

#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "members `{Self}` cannot be declared in schema `{Schema}`",
    note = "each member's schema requirements must be implemented by `{Schema}`",
    note = "a members tuple holds at most 24 members; nest a tuple or fragment to declare more"
)]
pub trait FragmentMembers<Schema, Set, Witness> {
    type TruthRequirements;

    fn lower(
        builder: Builder<Schema>,
        prefix: &str,
        state: &mut Lowering,
    ) -> Result<Builder<Schema>, Denial>;
    fn lower_extensions(
        builder: Builder<Schema>,
        _: &str,
        _: &mut Lowering,
    ) -> Result<Builder<Schema>, Denial> {
        Ok(builder)
    }
    fn visit_compensating_action<Visitor>(
        source: std::any::TypeId,
        visitor: Visitor,
    ) -> Result<Visitor::Output, Visitor>
    where
        Schema: crate::application_schema::ApplicationSchema,
        Visitor: crate::application_aftermath::ApplicationCorrectionVisitor<Schema>,
    {
        let _ = source;
        Err(visitor)
    }
}
#[doc(hidden)]
pub trait AspectMembers<Schema, Set, Witness> {
    fn lower(
        builder: Builder<Schema>,
        prefix: &str,
        entity: &str,
        state: &mut Lowering,
    ) -> Result<Builder<Schema>, Denial>;
}
#[doc(hidden)]
pub trait RelationMembers<Schema, Set, Witness> {
    type TruthRequirements;

    fn lower(
        builder: Builder<Schema>,
        prefix: &str,
        entity: &str,
        state: &mut Lowering,
    ) -> Result<Builder<Schema>, Denial>;
}

impl<S, Set> FragmentMembers<S, Set, ()> for () {
    type TruthRequirements = ();

    fn lower(builder: Builder<S>, _: &str, _: &mut Lowering) -> Result<Builder<S>, Denial> {
        Ok(builder)
    }
}
impl<S, Set> AspectMembers<S, Set, ()> for () {
    fn lower(
        builder: Builder<S>,
        _: &str,
        _: &str,
        _: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        Ok(builder)
    }
}
impl<S, Set> RelationMembers<S, Set, ()> for () {
    type TruthRequirements = ();

    fn lower(
        builder: Builder<S>,
        _: &str,
        _: &str,
        _: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        Ok(builder)
    }
}

impl<S, Set, Members, W> FragmentMember<S, Set, NestedWitness<W>> for Members
where
    Members: FragmentMembers<S, Set, W>,
{
    type TruthRequirements = Members::TruthRequirements;

    fn lower(
        builder: Builder<S>,
        prefix: &str,
        state: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        <Members as FragmentMembers<S, Set, W>>::lower(builder, prefix, state)
    }
    fn lower_extensions(
        builder: Builder<S>,
        prefix: &str,
        state: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        <Members as FragmentMembers<S, Set, W>>::lower_extensions(builder, prefix, state)
    }
    fn visit_compensating_action<Visitor>(
        source: std::any::TypeId,
        visitor: Visitor,
    ) -> Result<Visitor::Output, Visitor>
    where
        S: crate::application_schema::ApplicationSchema,
        Visitor: crate::application_aftermath::ApplicationCorrectionVisitor<S>,
    {
        <Members as FragmentMembers<S, Set, W>>::visit_compensating_action(source, visitor)
    }
}
impl<S, Set, Members, W> AspectMember<S, Set, NestedWitness<W>> for Members
where
    Members: AspectMembers<S, Set, W>,
{
    fn lower(
        builder: Builder<S>,
        prefix: &str,
        entity: &str,
        state: &mut Lowering,
    ) -> Result<Builder<S>, Denial> {
        <Members as AspectMembers<S, Set, W>>::lower(builder, prefix, entity, state)
    }
}

pub(super) fn lower_aspect<S, Set, A>(
    mut builder: Builder<S>,
    prefix: &str,
    entity: &str,
    optional: bool,
    group_contract: Option<&[u8; 32]>,
    state: &mut Lowering,
) -> Result<Builder<S>, Denial>
where
    A: Aspect,
    Set: Record<A::Row>,
{
    let shape = <Set as Record<A::Row>>::record();
    let columns = shape.columns("").map_err(|cause| Denial::InvalidRecord {
        path: format!("{prefix}.{}.{}", A::NAME, cause.path()),
    })?;
    builder
        .member_provenance
        .fragments
        .register_bindings(shape.bindings());
    let definition = builder
        .member_provenance
        .fragments
        .catalog
        .aspect::<Set, A>(prefix, entity, &columns, optional)?;
    aspect::emit(builder, &definition, group_contract, state)
}

mod tuples;

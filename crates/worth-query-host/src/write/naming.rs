//! Persistent names assigned by a declared writer.

use worth_query_decl::lowering::{
    Declares, Entity, Naming, WorthEntity, WorthNameDiscriminator, WorthNameRole, Writes,
};
use worth_query_decl::{lowering::SplitsWith, EntityRef};
use worth_relational::{Birth, EntityName, NameSpec, NamingBatch, OfEntity};

use super::Draft;
use crate::Error;

impl<P: worth_query_decl::lowering::ProgramScope, A> Draft<'_, P, A> {
    #[inline]
    pub(crate) fn name_entity_inner<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        scheme: &'static str,
        occurrence: &[u8],
    ) -> Result<(EntityName, Birth), Error>
    where
        P: worth_query_decl::WorthProgram + Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.name_entity::<E>(id, scheme, occurrence)
    }

    #[inline]
    pub(crate) fn named_inner<
        S: worth_query_decl::lowering::WorthNamingScheme<Target: WorthEntity>,
    >(
        &mut self,
        row: EntityRef<S::Target>,
    ) -> Result<worth_query_decl::NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        self.inner.named::<S>(row)
    }

    /// Replace a broken selection with one of its currently visible candidates.
    pub fn repair<E, T, I>(
        &mut self,
        row: EntityRef<E>,
        field: worth_query_decl::lowering::FieldRef<E, worth_query_decl::FollowRef<T>, I>,
        candidate: EntityRef<T>,
    ) -> Result<(), Error>
    where
        E: worth_query_decl::lowering::Follows<I>,
        T: worth_query_decl::lowering::EmittedEntity,
        I: super::rows::Settable<E, A>,
        P: Declares<Entity, E> + Declares<Entity, T>,
    {
        use worth_query_decl::lowering::{EmittedNames, FieldType};
        use worth_value::Value;
        let layout = self.inner.core.lowered.layout(row.id().table())?;
        let (standing, _, _) = layout
            .fields()
            .get(field.index())
            .and_then(|f| f.pick())
            .ok_or_else(|| Error::undeclared(field.name()))?;
        let cells = self
            .inner
            .fields()?
            .read_slots((row.id().table(), row.id()), &[field.index(), standing])?
            .ok_or_else(|| Error::not_found_entity(row.id()))?;
        let invalid = || Error::unsupported(field.name(), "repair requires a broken selection");
        let [Some(Value::Name(name)), Some(value)] = cells.as_slice() else {
            return Err(invalid());
        };
        if worth_query_decl::NameStanding::from_value(value)?
            != worth_query_decl::NameStanding::Choose
        {
            return Err(invalid());
        }
        let scheme = self.inner.core.lowered.typed_scheme::<EmittedNames<T>>()?;
        let chosen = self
            .inner
            .tx
            .repair_candidate(**name, candidate.id(), scheme)?;
        self.set(
            row,
            field,
            worth_query_decl::FollowRef::from_value(&Value::name(chosen))?,
        )
    }

    /// Require every registered `#[worth(follows)]` field for this immediate
    /// disclosure owner to resolve now and at publication. The owner may itself
    /// be a child. Tables with no matching `AllFollows` obligations are refused.
    pub fn require_all_unbroken<O: WorthEntity>(&mut self, owner: EntityRef<O>) -> Result<(), Error>
    where
        P: Declares<Entity, O>,
    {
        use worth_query_decl::{lowering::BranchGateDecl, AllFollows};
        use worth_relational::PolicyGate;

        let core = &self.inner.core;
        let gate = BranchGateDecl::reference::<AllFollows>().id();
        for declared in core.program.parts().installed_policies() {
            let Some(policy) = core.lowered.schema().branch_policy(Some(declared.id()))? else {
                continue;
            };
            for rule in policy.gates() {
                if let PolicyGate::References(id, fields) = rule
                    && *id == gate
                    && fields
                        .iter()
                        .any(|field| field.owner.unwrap_or(field.table) == O::ENTITY.table())
                {
                    return self.require_unbroken_inner::<AllFollows, _>(owner);
                }
            }
        }
        Err(Error::unsupported(
            O::ROW_NAME,
            "require_all_unbroken expects the immediate disclosure owner of a registered followed field",
        ))
    }

    /// Require this followed field to resolve throughout the owner's scope,
    /// including at publication of this action's settled destination.
    pub fn unbroken<
        E,
        T: worth_query_decl::lowering::EmittedEntity,
        I: worth_query_decl::lowering::FieldMarker + 'static,
    >(
        &mut self,
        _: worth_query_decl::lowering::FieldRef<E, worth_query_decl::FollowRef<T>, I>,
        owner: EntityRef<E::Owner>,
    ) -> Result<(), Error>
    where
        E: worth_query_decl::lowering::ClassChild + worth_query_decl::lowering::Follows<I>,
        P: Declares<Entity, E> + Declares<Entity, E::Owner>,
    {
        self.require_unbroken_inner::<worth_query_decl::lowering::FieldRef<E, worth_query_decl::FollowRef<T>, I>, _>(owner)
    }

    #[inline]
    pub(crate) fn require_unbroken_inner<
        G: worth_query_decl::lowering::WorthReferenceGate,
        O: WorthEntity,
    >(
        &mut self,
        owner: EntityRef<O>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, O>,
    {
        self.inner.require_unbroken::<G, O>(owner)
    }

    #[inline]
    pub(crate) fn verify_name_inner(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        Ok(self.inner.view.verify_name(bytes)?)
    }

    #[inline]
    pub(crate) fn split_entity_inner<S, D>(
        &mut self,
        parent: EntityName,
        role: S::Role,
        parts: &[(D, EntityRef<S::Target>)],
    ) -> Result<Vec<EntityName>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
        A: Writes<S::Target>,
    {
        self.inner.split_entity::<S, D>(parent, role, parts)
    }
}

impl<P: worth_query_decl::WorthProgram, A> Draft<'_, P, A> {
    /// Applies a naming batch to schemes without typed split rules.
    #[inline]
    pub(crate) fn rename_inner<E: WorthEntity>(
        &mut self,
        batch: &NamingBatch<OfEntity>,
    ) -> Result<Vec<Vec<EntityName>>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.rename::<E>(batch)
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn name_entity<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        scheme: &'static str,
        occurrence: &[u8],
    ) -> Result<(EntityName, Birth), Error> {
        self.visible(id.id())?;
        let spec = NameSpec::new(self.core.lowered.scheme::<E>(scheme)?, occurrence);
        let born = self.tx.name_entity(id.id(), &spec)?;
        self.log.wrote(E::ENTITY.name(), self.active_action);
        Ok(born)
    }

    pub(super) fn split_entity<S, D>(
        &mut self,
        parent: EntityName,
        role: S::Role,
        parts: &[(D, EntityRef<S::Target>)],
    ) -> Result<Vec<EntityName>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
    {
        let scheme = self.core.lowered.typed_scheme::<S>()?;
        let parts: Vec<_> = parts.iter().map(|(value, row)| (value, row.id())).collect();
        let names = self.tx.split_entity(parent, scheme, role.tag(), &parts)?;
        self.log.wrote(S::Target::ENTITY.name(), self.active_action);
        Ok(names)
    }

    pub(super) fn rename<E: WorthEntity>(
        &mut self,
        batch: &NamingBatch<OfEntity>,
    ) -> Result<Vec<Vec<EntityName>>, Error> {
        self.log.wrote(E::ENTITY.name(), self.active_action);
        for holder in batch.entity_holders() {
            let layout = self.core.lowered.layout(holder.table())?;
            self.log.wrote(layout.name(), self.active_action);
        }
        Ok(self.tx.name(batch)?)
    }

    fn named<S: worth_query_decl::lowering::WorthNamingScheme<Target: WorthEntity>>(
        &mut self,
        row: EntityRef<S::Target>,
    ) -> Result<worth_query_decl::NamedRef<S>, Error> {
        use worth_query_decl::lowering::FieldType;
        self.visible(row.id())?;
        let scheme = self.core.lowered.typed_scheme::<S>()?;
        let name = self.tx.named(row.id(), scheme)?;
        Ok(worth_query_decl::NamedRef::from_value(
            &worth_value::Value::name(name),
        )?)
    }

    fn require_unbroken<G: worth_query_decl::lowering::WorthReferenceGate, O: WorthEntity>(
        &mut self,
        owner: EntityRef<O>,
    ) -> Result<(), Error> {
        self.visible(owner.id())?;
        self.tx.require_unbroken(
            worth_query_decl::lowering::BranchGateDecl::reference::<G>().id(),
            owner.id(),
        )?;
        Ok(())
    }
}

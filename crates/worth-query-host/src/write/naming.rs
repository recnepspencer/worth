//! Persistent names assigned by a declared writer.

use worth_query_decl::{
    Declares, Entity, EntityRef, Naming, SplitsWith, WorthEntity, WorthNameDiscriminator,
    WorthNameRole, Writes,
};
use worth_relational::{Birth, EntityName, NameSpec, NamingBatch, OfEntity};

use super::Draft;
use crate::Error;

impl<P, A> Draft<'_, P, A> {
    /// Gives row `id` a persistent name of declared scheme `scheme`, born
    /// from `occurrence` (the stable bytes that identify how it arose).
    pub fn name_entity<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        scheme: &'static str,
        occurrence: &[u8],
    ) -> Result<(EntityName, Birth), Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.visible(id.id())?;
        let spec = NameSpec::new(self.core.lowered.scheme::<E>(scheme)?, occurrence);
        let born = self.tx.name_entity(id.id(), &spec)?;
        self.log.wrote(E::ENTITY.name());
        Ok(born)
    }

    /// Retires a live parent and mints one name per distinct discriminator,
    /// in caller order. Each holder must be live, writable and unnamed.
    pub fn split_entity<S, D>(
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
        let scheme = self.core.lowered.typed_scheme::<S>()?;
        let parts: Vec<_> = parts.iter().map(|(value, row)| (value, row.id())).collect();
        let names = self.tx.split_entity(parent, scheme, role.tag(), &parts)?;
        self.log.wrote(S::Target::ENTITY.name());
        Ok(names)
    }

    /// Applies a naming batch to schemes without typed split rules.
    pub fn rename(&mut self, batch: &NamingBatch<OfEntity>) -> Result<Vec<Vec<EntityName>>, Error> {
        Ok(self.tx.name(batch)?)
    }
}

impl<P, A> Draft<'_, P, A> {
    /// Mint a scheme-checked handle, including a name born in this draft.
    pub fn named<S: worth_query_decl::WorthNamingScheme<Target: WorthEntity>>(
        &mut self,
        row: EntityRef<S::Target>,
    ) -> Result<worth_query_decl::NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        use worth_query_decl::FieldType;
        self.visible(row.id())?;
        let scheme = self.core.lowered.typed_scheme::<S>()?;
        let name = self.tx.named(row.id(), scheme)?;
        Ok(worth_query_decl::NamedRef::from_value(
            &worth_value::Value::name(name),
        )?)
    }

    /// A tracked, owner-scoped release prerequisite, checked again after settlement.
    pub fn require_unbroken<G: worth_query_decl::WorthReferenceGate, O: WorthEntity>(
        &mut self,
        owner: EntityRef<O>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, O>,
    {
        self.visible(owner.id())?;
        self.tx.require_unbroken(
            worth_query_decl::BranchGateDecl::reference::<G>().id(),
            owner.id(),
        )?;
        Ok(())
    }
}

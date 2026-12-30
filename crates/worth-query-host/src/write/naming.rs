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
    #[inline]
    pub fn name_entity<E: WorthEntity>(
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

    /// Retires a live parent and mints one name per distinct discriminator,
    /// in caller order. Each holder must be live, writable and unnamed.
    #[inline]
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
        self.inner.split_entity::<S, D>(parent, role, parts)
    }
}

impl<P: worth_query_decl::WorthProgram, A> Draft<'_, P, A> {
    /// Applies a naming batch to schemes without typed split rules.
    #[inline]
    pub fn rename(&mut self, batch: &NamingBatch<OfEntity>) -> Result<Vec<Vec<EntityName>>, Error> {
        self.inner.rename(batch)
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
        self.log.wrote(E::ENTITY.name());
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
        self.log.wrote(S::Target::ENTITY.name());
        Ok(names)
    }

    pub(super) fn rename(
        &mut self,
        batch: &NamingBatch<OfEntity>,
    ) -> Result<Vec<Vec<EntityName>>, Error> {
        Ok(self.tx.name(batch)?)
    }
}

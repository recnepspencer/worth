use super::{
    admit_scheme, AspectLayout, EntityLayout, Error, HomeLayout, Lowered, LoweredIndex,
    ProgramDecl, QueryDecl, RowScope, SchemaAspectId, Settling, TableId, WorthEntity,
    WorthNamingScheme,
};

impl Lowered {
    /// The table and aspect producer `name`'s tier-one output settles in.
    pub(crate) fn produced(&self, name: &'static str) -> Result<(TableId, SchemaAspectId), Error> {
        self.produced
            .get(name)
            .copied()
            .ok_or(Error::ProducerUnregistered { producer: name })
    }

    /// The program's declaration of the query named `name`, with the
    /// layout of the entity it reads.
    pub(crate) fn registered_query<'p>(
        &'p self,
        program: &'p ProgramDecl,
        name: &'static str,
    ) -> Result<(&'p QueryDecl, &'p EntityLayout), Error> {
        let query = (program.parts().queries.iter()).find(|query| query.name() == name);
        let query = query.ok_or(Error::Undeclared { name })?;
        let from = program.entity(query.from());
        let from = from.ok_or(Error::Undeclared { name: query.from() })?;
        Ok((query, self.layout(from.table())?))
    }

    /// The layout of the branch entity whose rows live in `table`.
    pub(crate) fn layout(&self, table: TableId) -> Result<&EntityLayout, Error> {
        let layout = self.layouts.get(&table);
        Ok(layout.ok_or(worth_relational::Error::UnknownTable(table))?)
    }

    /// The producer of the settled rows in `table`, if they are.
    pub(crate) fn settling(&self, table: TableId) -> Option<&Settling> {
        self.settling.get(&table)
    }

    pub(crate) fn aspect(&self, record: &'static str) -> Result<&AspectLayout, Error> {
        (self.aspects.get(record)).ok_or(Error::Undeclared { name: record })
    }

    /// The layout of a keyed record or a home entity.
    pub(crate) fn home(&self, row: &'static str) -> Result<&HomeLayout, Error> {
        (self.homes.get(row)).ok_or(Error::Undeclared { name: row })
    }

    /// Whether `table` holds a home entity's rows, which a branch row's
    /// reference keeps alive.
    pub(crate) fn is_home_entity(&self, table: worth_id::TableId) -> bool {
        (self.homes.values())
            .any(|home| home.key.is_none() && home.scope == RowScope::Home && home.table == table)
    }

    pub(crate) fn declared_relation_name(&self, kind: u32) -> Option<&'static str> {
        self.relations
            .iter()
            .find(|(_, k)| **k == kind)
            .map(|(name, _)| *name)
    }

    /// The declared relation of kind `kind`, or for an owner edge the
    /// owned entity.
    pub(crate) fn relation_name(&self, kind: u32) -> Option<&'static str> {
        self.declared_relation_name(kind).or_else(|| {
            (self.layouts.values())
                .find(|layout| layout.owner.is_some_and(|owner| owner.relation == kind))
                .map(|layout| layout.name)
        })
    }

    pub(crate) fn relation(&self, name: &'static str) -> Result<u32, Error> {
        self.relations
            .get(name)
            .copied()
            .ok_or(Error::Undeclared { name })
    }

    pub(crate) fn index(&self, name: &'static str) -> Result<LoweredIndex, Error> {
        self.indexes
            .get(name)
            .copied()
            .ok_or(Error::Undeclared { name })
    }

    /// The indexes declared over the entity in `table`, in name order.
    pub(crate) fn indexes_on(
        &self,
        table: TableId,
    ) -> impl Iterator<Item = (&'static str, LoweredIndex)> + '_ {
        self.indexes
            .iter()
            .filter(move |(_, index)| index.table == table)
            .map(|(name, index)| (*name, *index))
    }

    pub(crate) fn scheme<E: WorthEntity>(&self, name: &'static str) -> Result<u32, Error> {
        self.schemes
            .get(name)
            .filter(|(_, decl)| decl.entity() == E::ENTITY.name())
            .map(|(id, _)| *id)
            .ok_or(Error::Undeclared { name })
    }

    pub(crate) fn pick_scheme(&self, field: &worth_query_decl::FieldDecl) -> Result<u32, Error> {
        field
            .name_scheme()
            .and_then(|s| self.schemes.get(s.name()))
            .map(|(id, _)| *id)
            .ok_or(Error::Undeclared { name: field.name() })
    }

    pub(crate) fn typed_scheme<S: WorthNamingScheme>(&self) -> Result<u32, Error>
    where
        S::Target: WorthEntity,
    {
        admit_scheme::<S>(&self.schemes)
    }
}

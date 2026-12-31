use std::collections::BTreeMap;

use super::{
    AspectLayout, EntityLayout, Error, HomeLayout, Lowered, LoweredIndex, NamingSchemeDecl,
    ProgramDecl, QueryDecl, RowScope, SchemaAspectId, Settling, TableId, WorthEntity,
    WorthNamingScheme,
};

/// Each declared naming scheme's lowered id and declaration, by name.
pub(crate) type Schemes = BTreeMap<&'static str, (u32, NamingSchemeDecl)>;

/// The lowered id of `S`: a scheme the program declares exactly as `S`
/// states it, naming `S::Target`. Every typed use of a scheme admits it
/// here, so no witness names a scheme for an entity it does not name.
pub(crate) fn admit_scheme<S: WorthNamingScheme>(schemes: &Schemes) -> Result<u32, Error>
where
    S::Target: WorthEntity,
{
    let name = S::SCHEME.name();
    let target = <S::Target as WorthEntity>::ENTITY.name();
    (schemes.get(name))
        .filter(|(_, decl)| *decl == S::SCHEME && decl.entity() == target)
        .map(|(id, _)| *id)
        .ok_or(Error::Undeclared { name })
}

impl Lowered {
    /// The table and aspect producer `name`'s tier-one output settles in.
    pub fn output(&self, name: &'static str) -> Result<(TableId, SchemaAspectId), Error> {
        self.produced
            .get(name)
            .copied()
            .ok_or(Error::ProducerUnregistered { producer: name })
    }

    /// The program's declaration of the query named `name`, with the
    /// layout of the entity it reads.
    pub fn registered_query<'p>(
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
    pub fn layout(&self, table: TableId) -> Result<&EntityLayout, Error> {
        let layout = self.layouts.get(&table);
        Ok(layout.ok_or(worth_relational::Error::UnknownTable(table))?)
    }

    /// The producer of the settled rows in `table`, if they are.
    pub fn settling(&self, table: TableId) -> Option<&Settling> {
        self.settling.get(&table)
    }

    pub fn aspect(&self, record: &'static str) -> Result<&AspectLayout, Error> {
        (self.aspects.get(record)).ok_or(Error::Undeclared { name: record })
    }

    /// The layout of a keyed record or a home entity.
    pub fn home(&self, row: &'static str) -> Result<&HomeLayout, Error> {
        (self.homes.get(row)).ok_or(Error::Undeclared { name: row })
    }

    /// Whether `table` holds a home entity's rows, which a branch row's
    /// reference keeps alive.
    pub fn is_home_entity(&self, table: worth_id::TableId) -> bool {
        (self.homes.values())
            .any(|home| home.key.is_none() && home.scope == RowScope::Home && home.table == table)
    }

    pub fn declared_relation_name(&self, kind: u32) -> Option<&'static str> {
        self.relations
            .iter()
            .find(|(_, k)| **k == kind)
            .map(|(name, _)| *name)
    }

    /// The declared relation of kind `kind`, or for an owner edge the
    /// owned entity.
    pub fn relation_name(&self, kind: u32) -> Option<&'static str> {
        self.declared_relation_name(kind).or_else(|| {
            (self.layouts.values())
                .find(|layout| layout.owner.is_some_and(|owner| owner.relation == kind))
                .map(|layout| layout.name)
        })
    }

    pub fn relation(&self, name: &'static str) -> Result<u32, Error> {
        self.relations
            .get(name)
            .copied()
            .ok_or(Error::Undeclared { name })
    }

    pub fn index(&self, name: &'static str) -> Result<LoweredIndex, Error> {
        self.indexes
            .get(name)
            .copied()
            .ok_or(Error::Undeclared { name })
    }

    /// The indexes declared over the entity in `table`, in name order.
    pub fn indexes_on(
        &self,
        table: TableId,
    ) -> impl Iterator<Item = (&'static str, LoweredIndex)> + '_ {
        self.indexes
            .iter()
            .filter(move |(_, index)| index.table == table)
            .map(|(name, index)| (*name, *index))
    }

    pub fn scheme<E: WorthEntity>(&self, name: &'static str) -> Result<u32, Error> {
        self.schemes
            .get(name)
            .filter(|(_, decl)| decl.entity() == E::ENTITY.name())
            .map(|(id, _)| *id)
            .ok_or(Error::Undeclared { name })
    }

    pub fn pick_scheme(&self, field: &worth_query_decl::lowering::FieldDecl) -> Result<u32, Error> {
        field
            .name_scheme()
            .and_then(|s| self.schemes.get(s.name()))
            .map(|(id, _)| *id)
            .ok_or(Error::Undeclared { name: field.name() })
    }

    pub fn typed_scheme<S: WorthNamingScheme>(&self) -> Result<u32, Error>
    where
        S::Target: WorthEntity,
    {
        admit_scheme::<S>(&self.schemes)
    }

    /// The aspect and position holding declared field `field` of the entity
    /// in `table`: the field's own aspect, whose one field it is.
    pub fn field_cell(
        &self,
        table: TableId,
        field: usize,
    ) -> Result<(worth_id::SchemaAspectId, usize), Error> {
        Ok((self.layout(table)?.aspect_of(field)?, 0))
    }
}

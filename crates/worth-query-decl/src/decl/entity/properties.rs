use super::*;

impl EntityDecl {
    /// The program's principals are rows of this table: a registered
    /// principal's id names a row of it, which an action places on a
    /// branch ([`WorthPrincipal`]) to relate it like any other row.
    pub const fn principal(self) -> Self {
        Self {
            principal: true,
            ..self
        }
    }

    pub const fn is_principal(&self) -> bool {
        self.principal
    }

    /// Discloses every row exactly with the row of `owner` (in `table`)
    /// its field at `via` names.
    pub const fn disclosed_with(self, owner: &'static str, table: TableId, via: u16) -> Self {
        Self {
            disclosed: Some(DisclosedWith { owner, table, via }),
            ..self
        }
    }

    /// The immediate owner whose grant covers this row. Instance
    /// membership still requires the native edge at evaluation time.
    #[doc(hidden)]
    pub const fn shares_disclosure_class(&self, input: &Self) -> bool {
        crate::names::same_name(self.disclosure_class(), input.disclosure_class())
    }

    pub(crate) const fn disclosure_class(&self) -> &'static str {
        match self.disclosure_owner() {
            Some(class) => class.owner(),
            None => self.name(),
        }
    }

    pub const fn disclosure_owner(&self) -> Option<DisclosedWith> {
        self.disclosed
    }

    #[doc(hidden)]
    pub const fn __frozen_when(
        mut self,
        field: u16,
        encode: fn() -> Result<worth_value::Value, Error>,
    ) -> Self {
        self.freeze = Some(FrozenWhen { field, encode });
        self
    }

    /// State field and canonical enum column that freeze this class.
    pub fn frozen_when(&self) -> Result<Option<(usize, worth_value::Value)>, Error> {
        self.freeze
            .map(|rule| Ok((usize::from(rule.field), (rule.encode)()?)))
            .transpose()
    }

    /// Every entity reference a row holds names a row of its own disclosure
    /// scope, unless the field is declared `cross_partition`.
    pub const fn partition_isolated(self) -> Self {
        Self {
            isolated: true,
            ..self
        }
    }

    pub const fn is_partition_isolated(&self) -> bool {
        self.isolated
    }

    pub const fn fields(self, fields: &'static [FieldDecl]) -> Self {
        Self { fields, ..self }
    }

    pub const fn unique(self, unique: &'static [UniqueDecl]) -> Self {
        Self { unique, ..self }
    }

    pub const fn one_of(self, one_of: &'static [OneOfDecl]) -> Self {
        Self { one_of, ..self }
    }

    /// Indexes declared on the entity's own fields.
    pub const fn indexes(self, indexes: &'static [IndexDecl]) -> Self {
        Self { indexes, ..self }
    }

    /// Inline foreign-key relations declared on the entity's own fields.
    pub const fn inline_relations(
        self,
        inline_relations: &'static [crate::decl::RelationDecl],
    ) -> Self {
        Self {
            inline_relations,
            ..self
        }
    }

    pub const fn inline_relation_decls(&self) -> &'static [crate::decl::RelationDecl] {
        self.inline_relations
    }

    /// Inline topological ranks declared on the entity's own rank field.
    pub const fn topological_ranks(
        self,
        topological_ranks: &'static [crate::decl::TopologicalRank],
    ) -> Self {
        Self {
            topological_ranks,
            ..self
        }
    }

    pub const fn topological_rank_decls(&self) -> &'static [crate::decl::TopologicalRank] {
        self.topological_ranks
    }

    /// Owned by rows of `parent` (in `table`), keyed by the field at `key`
    /// if any.
    pub const fn owned_by(self, parent: &'static str, table: TableId, key: Option<u16>) -> Self {
        Self {
            owner: Some(OwnerDecl { parent, table, key }),
            ..self
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn version(&self) -> u16 {
        self.version
    }

    pub const fn scope(&self) -> RowScope {
        self.scope
    }

    pub const fn table(&self) -> TableId {
        self.table
    }

    /// Refuses a table, the entity's or its owner's, that is not
    /// [`TableId::derive`] of the persisted name.
    pub(crate) fn check_tables(&self) -> Result<(), Error> {
        let owner = self
            .owner
            .map(|owner| owner.table == TableId::derive(owner.parent));
        if self.table != TableId::derive(self.name) || owner == Some(false) {
            return Err(Error::invalid(
                self.name,
                "an entity's table, and its owner's, derive from the persisted names",
            ));
        }
        Ok(())
    }

    /// Recover the untyped coordinate at a declared field position.
    pub fn field_id(&self, index: usize) -> Option<FieldId> {
        self.fields.get(index)?;
        Some(FieldId::new(self.name(), u16::try_from(index).ok()?))
    }

    pub const fn field_decls(&self) -> &'static [FieldDecl] {
        self.fields
    }

    pub const fn unique_decls(&self) -> &'static [UniqueDecl] {
        self.unique
    }

    pub const fn one_of_decls(&self) -> &'static [OneOfDecl] {
        self.one_of
    }

    pub const fn index_decls(&self) -> &'static [IndexDecl] {
        self.indexes
    }

    pub const fn owner(&self) -> Option<OwnerDecl> {
        self.owner
    }

    /// The one schema descriptor of the entity's own fields.
    pub fn schema(&self) -> Result<SchemaDescriptor, Error> {
        lower(self.name, self.version, self.fields)
    }
}

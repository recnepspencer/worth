//! A program after assembly: its declarations, lowered schemas and admitted
//! query filters.

use std::collections::BTreeMap;

use worth_authz::{BranchAuthorization, BranchProtection, Rights, RowFilter, RowShape};
use worth_value::SchemaDescriptor;

use super::assemble::{check_rows, declared_indexes, Catalog};
use super::governance::check_governance;
use super::parts::ProgramParts;
use super::uses::check_uses;
use crate::decl::protection_for;
use crate::names::check_name;
use crate::row::row_shape;
use crate::{
    AbilitySetDecl, ActionDecl, BranchRuleDecl, EntityDecl, Error, IndexDecl, NamingSchemeDecl,
    ProducerDecl, QueryDecl, RecordDecl, RelationDecl, RuleDecl,
};

/// A checked program: every declaration resolves, every law holds, every
/// row shape is lowered to its one [`SchemaDescriptor`].
#[derive(Clone, Debug)]
pub struct ProgramDecl {
    name: &'static str,
    version: u16,
    parts: ProgramParts,
    schemas: BTreeMap<&'static str, SchemaDescriptor>,
    filters: BTreeMap<&'static str, RowFilter>,
    indexes: Vec<IndexDecl>,
    abilities: Rights,
}

impl ProgramDecl {
    /// Checks and lowers `parts` as the program `name` at `version`.
    pub fn assemble(name: &'static str, version: u16, parts: &ProgramParts) -> Result<Self, Error> {
        check_name(name)?;
        let catalog = Catalog::new(parts)?;
        check_rows(&catalog)?;
        let filters = check_uses(&catalog)?;
        let abilities = check_governance(&catalog)?;
        let mut schemas = BTreeMap::new();
        for entity in parts.entities {
            schemas.insert(entity.name(), entity.schema()?);
        }
        for record in parts.records {
            schemas.insert(record.name(), record.schema()?);
        }
        for relation in parts.relations {
            schemas.insert(relation.name(), relation.schema()?);
        }
        for action in parts.actions {
            schemas.insert(action.name(), action.input_schema()?);
        }
        Ok(Self {
            name,
            version,
            parts: *parts,
            schemas,
            filters,
            indexes: parts
                .indexes
                .iter()
                .chain(declared_indexes(parts))
                .copied()
                .collect(),
            abilities,
        })
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    /// The schema of the entity, record, relation payload or action input
    /// called `name`.
    pub fn schema(&self, name: &str) -> Option<&SchemaDescriptor> {
        self.schemas.get(name)
    }

    /// The disclosure shape of the entity, record or relation `name`.
    pub fn row_shape(&self, name: &str) -> Option<RowShape> {
        let fields = self
            .entity(name)
            .map(EntityDecl::field_decls)
            .or_else(|| {
                self.records()
                    .iter()
                    .find(|r| r.name() == name)
                    .map(RecordDecl::field_decls)
            })
            .or_else(|| {
                self.relations()
                    .iter()
                    .find(|r| r.name() == name)
                    .map(RelationDecl::field_decls)
            })?;
        Some(row_shape(fields))
    }

    pub fn entity(&self, name: &str) -> Option<&EntityDecl> {
        self.parts
            .entities
            .iter()
            .find(|entity| entity.name() == name)
    }

    pub fn entities(&self) -> &'static [EntityDecl] {
        self.parts.entities
    }

    pub fn records(&self) -> &'static [RecordDecl] {
        self.parts.records
    }

    pub fn relations(&self) -> &'static [RelationDecl] {
        self.parts.relations
    }

    pub fn actions(&self) -> &'static [ActionDecl] {
        self.parts.actions
    }

    pub fn queries(&self) -> &'static [QueryDecl] {
        self.parts.queries
    }

    /// The admitted filter of the query `name`, if it declares one.
    pub fn query_filter(&self, name: &str) -> Option<&RowFilter> {
        self.filters.get(name)
    }

    pub fn producers(&self) -> &'static [ProducerDecl] {
        self.parts.producers
    }

    /// Every index: those declared as index types, then those declared on
    /// entity and record fields.
    pub fn indexes(&self) -> &[IndexDecl] {
        &self.indexes
    }

    pub fn rules(&self) -> &'static [RuleDecl] {
        self.parts.rules
    }

    pub fn ability_sets(&self) -> &'static [AbilitySetDecl] {
        self.parts.abilities
    }

    /// Every declared domain ability.
    pub fn domain_rights(&self) -> Rights {
        self.abilities
    }

    pub fn branch_rules(&self) -> &'static [BranchRuleDecl] {
        self.parts.branches
    }

    /// The protection a new branch called `branch` is created with: the
    /// exact rule for it, else the longest matching prefix rule, else none.
    pub fn protection_for(&self, branch: &str) -> BranchProtection {
        protection_for(self.parts.branches, branch)
    }

    pub fn naming_schemes(&self) -> &'static [NamingSchemeDecl] {
        self.parts.naming
    }

    /// `authorization` with every relation's conflict-of-interest rule, so
    /// rules declared on the schema are decided like the policy's own.
    pub fn governed(&self, authorization: &BranchAuthorization) -> BranchAuthorization {
        let policy = (self.relations().iter())
            .fold(authorization.policy().clone(), |policy, relation| {
                relation.govern(policy)
            });
        BranchAuthorization::all_from(policy)
    }
}

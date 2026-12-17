//! A program after assembly: its declarations, lowered schemas and admitted
//! query filters.

use std::collections::BTreeMap;

use worth_authz::{
    BranchAuthorization, BranchProtection, FieldPolicy, Rights, RowFilter, RowShape,
};
use worth_value::SchemaDescriptor;

use super::assemble::{check_rows, Catalog};
use super::classes::check_classes;
use super::formulas::check_formulas;
use super::governance::check_governance;
use super::parts::ProgramParts;
use super::policy::check_policies;
use super::storage::check_storage;
use super::uses::check_uses;
use crate::decl::protection_for;
use crate::names::check_name;
use crate::row::row_shape;
use crate::{EntityDecl, Error, IndexDecl, RecordDecl, RelationDecl};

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
    produced: BTreeMap<&'static str, FieldPolicy>,
}

impl ProgramDecl {
    /// Checks and lowers `parts` as the program `name` at `version`.
    pub fn assemble(name: &'static str, version: u16, parts: &ProgramParts) -> Result<Self, Error> {
        check_name(name)?;
        let catalog = Catalog::new(parts)?;
        check_rows(&catalog)?;
        check_classes(&catalog)?;
        check_formulas(&catalog)?;
        let mut indexes = parts
            .indexes
            .iter()
            .chain(parts.declared_indexes())
            .copied()
            .collect();
        let filters = check_uses(&catalog, &mut indexes)?;
        // Governance names its refusal first: a scheme declared wrongly is
        // refused as such before it is refused as not lowered yet.
        let abilities = check_governance(&catalog)?;
        check_policies(&catalog, abilities)?;
        let produced = check_storage(&catalog, &filters)?;
        // Every list is named here, so a new one states whether it lowers
        // to a schema.
        let ProgramParts {
            entities,
            records,
            relations,
            actions,
            // Checked above; they read and write the schemas below.
            queries: _,
            producers: _,
            indexes: _,
            rules: _,
            abilities: _,
            branches: _,
            policies: _,
            naming: _,
            observed: _,
        } = *parts;
        let mut schemas = BTreeMap::new();
        for entity in entities {
            schemas.insert(entity.name(), entity.schema()?);
        }
        for record in records {
            schemas.insert(record.name(), record.schema()?);
        }
        for relation in relations {
            schemas.insert(relation.name(), relation.schema()?);
        }
        for action in actions {
            schemas.insert(action.name(), action.input_schema()?);
        }
        Ok(Self {
            name,
            version,
            parts: *parts,
            schemas,
            filters,
            indexes,
            abilities,
            produced,
        })
    }

    /// The policy required producer `name`'s output discloses under: the
    /// strictest field it may read.
    pub fn produced_policy(&self, name: &str) -> Option<FieldPolicy> {
        self.produced.get(name).copied()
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
                self.parts()
                    .records
                    .iter()
                    .find(|r| r.name() == name)
                    .map(RecordDecl::field_decls)
            })
            .or_else(|| {
                self.parts()
                    .relations
                    .iter()
                    .find(|r| r.name() == name)
                    .map(RelationDecl::field_decls)
            })?;
        Some(row_shape(fields))
    }

    /// Every list as the program declares it.
    pub fn parts(&self) -> &ProgramParts {
        &self.parts
    }

    pub fn entity(&self, name: &str) -> Option<&EntityDecl> {
        self.parts
            .entities
            .iter()
            .find(|entity| entity.name() == name)
    }

    /// The entity whose rows are the program's principals, if it declares
    /// one: assembly admits at most one.
    pub fn principal(&self) -> Option<&EntityDecl> {
        self.parts
            .entities
            .iter()
            .find(|entity| entity.is_principal())
    }

    /// The admitted filter of the query `name`, if it declares one.
    pub fn query_filter(&self, name: &str) -> Option<&RowFilter> {
        self.filters.get(name)
    }

    /// Every index: those declared as index types, then those declared on
    /// entity and record fields, then ordered probes required on unique
    /// keys, each named by the first query that required it.
    pub fn indexes(&self) -> &[IndexDecl] {
        &self.indexes
    }

    /// Every declared domain ability.
    pub fn domain_rights(&self) -> Rights {
        self.abilities
    }

    /// The protection a new branch called `branch` is created with: the
    /// exact rule for it, else the longest matching prefix rule, else none.
    pub fn protection_for(&self, branch: &str) -> BranchProtection {
        protection_for(self.parts.branches, branch)
    }

    /// `authorization` with the program's domain abilities declared and
    /// every relation's conflict-of-interest rule, so abilities and rules
    /// declared on the schema are decided like the policy's own.
    pub fn governed(&self, authorization: &BranchAuthorization) -> BranchAuthorization {
        let declared = authorization
            .policy()
            .clone()
            .with_abilities(self.abilities);
        let policy = (self.parts.relations.iter())
            .fold(declared, |policy, relation| relation.govern(policy));
        BranchAuthorization::all_from(policy)
    }
}

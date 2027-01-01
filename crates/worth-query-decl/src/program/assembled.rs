//! A program after assembly: its declarations, lowered schemas and admitted
//! query filters, derived formulas, merge conditions and gates.

use std::collections::BTreeMap;

use worth_authz::{BranchProtection, FieldPolicy, Rights, RowFilter, RowShape};
use worth_value::SchemaDescriptor;

use super::assemble::{check_rows, Catalog};
use super::classes::check_classes;
use super::formulas::check_formulas;
use super::governance::check_governance;
use super::parts::ProgramParts;
use super::plan::QueryAccessPlan;
use super::policy::check_policies;
use super::storage::check_storage;
use super::uses::check_uses;
use crate::decl::protection_for;
use crate::names::check_name;
use crate::row::row_shape;
use crate::{
    decl::EffectDecl, decl::EntityDecl, decl::IndexDecl, decl::RecordDecl, decl::RelationDecl,
    Error,
};

/// Which end of a relation the covered entity occupies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Incoming,
    Outgoing,
}

/// A checked program: every declaration resolves, every law holds, every
/// row shape is lowered to its one [`SchemaDescriptor`].
#[derive(Clone, Debug)]
pub struct ProgramDecl {
    name: &'static str,
    version: u16,
    parts: ProgramParts,
    naming: Vec<crate::naming::NamingSchemeDecl>,
    schemas: BTreeMap<&'static str, SchemaDescriptor>,
    expressions: Expressions,
    filters: BTreeMap<&'static str, RowFilter>,
    access: BTreeMap<&'static str, QueryAccessPlan>,
    entities: BTreeMap<&'static str, &'static EntityDecl>,
    relations: Vec<RelationDecl>,
    indexes: Vec<IndexDecl>,
    abilities: Rights,
    producer_refs: super::references::ProducerRefs,
    produced: BTreeMap<&'static str, FieldPolicy>,
}

/// Refuses an effect installed twice: it is its type, so a second one is
/// the same message again.
fn check_effects(effects: &[EffectDecl]) -> Result<(), Error> {
    let mut installed = effects.iter().enumerate();
    match installed.any(|(at, effect)| effects.iter().take(at).any(|one| one == effect)) {
        true => Err(Error::invalid("effects", "one effect is installed twice")),
        false => Ok(()),
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Expressions {
    pub(super) formulas: BTreeMap<(&'static str, usize), crate::decl::Formula>,
    pub(super) conditions: BTreeMap<(&'static str, usize), crate::decl::ManualCondition>,
    pub(super) references: BTreeMap<&'static str, Vec<(worth_id::TableId, usize)>>,
    pub(super) gates: BTreeMap<(&'static str, &'static str), crate::invariant::LoweredGate>,
}
impl ProgramDecl {
    /// The compiled derivation of an entity field.
    pub fn derivation(&self, entity: &'static str, index: usize) -> Option<&crate::decl::Formula> {
        self.expressions.formulas.get(&(entity, index))
    }
    /// The compiled escalation predicate of a manual field.
    pub fn manual_condition(
        &self,
        entity: &'static str,
        index: usize,
    ) -> Option<&crate::decl::ManualCondition> {
        self.expressions.conditions.get(&(entity, index))
    }
    /// Sorted source fields, including optional clears whose resolution can be withheld.
    pub fn reference_fields(&self, name: &str) -> Option<&[(worth_id::TableId, usize)]> {
        self.expressions.references.get(name).map(Vec::as_slice)
    }
    /// The single authority check for a branch field endpoint. Both images
    /// participate in Home reference tracking, even on a partial edit.
    pub fn reference_check(
        &self,
        slot: (&'static str, usize),
        home: bool,
        link: bool,
        written: bool,
        after: bool,
    ) -> crate::kernel::ReferenceCheck {
        crate::kernel::reference_check(
            home,
            link,
            self.producer_refs.contains(&slot),
            written,
            after,
        )
    }
    /// Gate names are local to their branch policy.
    pub fn gate(
        &self,
        policy: &'static str,
        name: &'static str,
    ) -> Option<&crate::invariant::LoweredGate> {
        self.expressions.gates.get(&(policy, name))
    }

    /// Checks and lowers `parts` as the program `name` at `version`.
    pub fn assemble(name: &'static str, version: u16, parts: &ProgramParts) -> Result<Self, Error> {
        check_name(name)?;
        check_effects(parts.effects)?;
        let catalog = Catalog::new(parts)?;
        check_rows(&catalog)?;
        super::paths::check(&catalog)?;
        super::pairs::check(&catalog)?;
        check_classes(&catalog)?;
        super::assemble::check_topological_ranks(&catalog)?;
        let producer_refs = super::references::check(&catalog)?;
        super::outputs::check(&catalog)?;
        super::cohorts::check(&catalog)?;
        let mut expressions = Expressions::default();
        check_formulas(&catalog, &mut expressions)?;
        let mut indexes = parts
            .indexes
            .iter()
            .chain(parts.declared_indexes())
            .copied()
            .collect();
        let mut filters = BTreeMap::new();
        let mut access = BTreeMap::new();
        for (name, query) in check_uses(&catalog, &mut indexes)? {
            if let Some(filter) = query.filter {
                filters.insert(name, RowFilter::from(filter));
            }
            access.insert(name, query.access);
        }
        super::structural::check(&catalog, &expressions, &indexes)?;
        let abilities = check_governance(&catalog)?;
        check_policies(&catalog, abilities, &mut expressions)?;
        let produced = check_storage(&catalog, &filters)?;
        // Every list is named here, so a new one states whether it lowers
        // to a schema.
        let ProgramParts {
            entities,
            settled,
            path_producers: _,
            pair_producers: _,
            records,
            relations,
            topological_ranks: _,
            folds: _,
            reaches: _,
            actions,
            // Checked above; they read and write the schemas below.
            queries: _,
            producers: _,
            reductions: _,
            indexes: _,
            rules: _,
            abilities: _,
            branches: _,
            policies: _,
            naming: _,
            observed: _,
            effects: _,
        } = *parts;
        let mut schemas = BTreeMap::new();
        for row in settled {
            schemas.insert(row.name(), row.layout().schema()?);
        }
        for entity in entities {
            schemas.insert(entity.name(), entity.schema()?);
        }
        for record in records {
            schemas.insert(record.name(), record.schema()?);
        }
        let mut relations = relations.to_vec();
        relations.sort_unstable_by_key(RelationDecl::name);
        for relation in &relations {
            schemas.insert(relation.name(), relation.schema()?);
        }
        for action in actions {
            schemas.insert(action.name(), action.input_schema()?);
        }
        Ok(Self {
            name,
            version,
            parts: *parts,
            entities: catalog.entities,
            naming: catalog.naming,
            relations,
            schemas,
            filters,
            access,
            expressions,
            indexes,
            abilities,
            producer_refs,
            produced,
        })
    }

    /// Requires one exact link watch per relation in this direction.
    pub fn require_relation_coverage<E: crate::decl::WorthEntity>(
        &self,
        direction: Direction,
        watches: impl AsRef<[crate::invariant::Watch]>,
    ) -> Result<(), Error> {
        self.check_coverage(&E::ENTITY, direction, watches.as_ref())
    }

    fn check_coverage(
        &self,
        entity: &EntityDecl,
        direction: Direction,
        watches: &[crate::invariant::Watch],
    ) -> Result<(), Error> {
        let check = |e: &EntityDecl| {
            if self.entity(e.name()) == Some(e) {
                Ok(())
            } else {
                Err(Error::invalid(
                    entity.name(),
                    "coverage requires the registered entity declaration",
                ))
            }
        };
        check(entity)?;
        let mut missing: std::collections::BTreeSet<_> = self
            .parts
            .relations
            .iter()
            .filter(|r| match direction {
                Direction::Incoming => r.to() == entity.name(),
                Direction::Outgoing => r.from() == entity.name(),
            })
            .map(RelationDecl::name)
            .collect();
        for watch in watches {
            watch.check(entity.name(), self.parts.relations, &check)?;
            if !watch.link().is_some_and(|(r, _)| missing.remove(r.name())) {
                return Err(Error::invalid(
                    entity.name(),
                    "expected a distinct link watch in the requested direction",
                ));
            }
        }
        if let Some(name) = missing.first() {
            return Err(Error::invalid(
                entity.name(),
                format!("missing {direction:?} relation `{name}`"),
            ));
        }
        Ok(())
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

    /// Explicit and emitted schemes, checked together during assembly.
    pub fn naming_schemes(&self) -> &[crate::naming::NamingSchemeDecl] {
        &self.naming
    }

    /// Every list as the program declares it.
    pub fn parts(&self) -> &ProgramParts {
        &self.parts
    }

    pub fn entity(&self, name: &str) -> Option<&EntityDecl> {
        self.entities.get(name).copied()
    }

    /// Entities in name order for assigning derived output ordinals.
    pub fn entities(&self) -> impl Iterator<Item = &'static EntityDecl> + '_ {
        self.entities.values().copied()
    }

    /// Relations in name order for schema installation.
    pub fn relations(&self) -> &[RelationDecl] {
        &self.relations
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

    /// How the rows of the query `name` are found.
    pub fn query_access(&self, name: &str) -> Option<&QueryAccessPlan> {
        self.access.get(name)
    }

    /// Indexes in slot order. Shared unique probes sort by entity and key
    /// fields, followed by explicit and field indexes in declared name order.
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
    pub fn governed(
        &self,
        authorization: &crate::authz::BranchAuthorization,
    ) -> worth_authz::BranchAuthorization {
        let declared = authorization
            .policy()
            .clone()
            .with_abilities(self.abilities);
        let policy =
            (self.relations.iter()).fold(declared, |policy, relation| relation.govern(policy));
        worth_authz::BranchAuthorization::all_from(policy)
    }
}

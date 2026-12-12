//! The static declarations a program lists.

use crate::{
    AbilitySetDecl, ActionDecl, BranchPolicyDecl, BranchRuleDecl, EntityDecl, IndexDecl,
    NamingSchemeDecl, ObservedChannelDecl, ProducerDecl, QueryDecl, RecordDecl, RelationDecl,
    RuleDecl,
};

/// Everything a program declares, as `worth_program!` lists it. A consumer
/// that lowers a program destructures it without `..`, so a new list is a
/// compile error until every consumer decides what it lowers to.
#[derive(Clone, Copy, Debug)]
// v2-guard: plain-data
pub struct ProgramParts {
    pub entities: &'static [EntityDecl],
    pub records: &'static [RecordDecl],
    pub relations: &'static [RelationDecl],
    pub actions: &'static [ActionDecl],
    pub queries: &'static [QueryDecl],
    pub producers: &'static [ProducerDecl],
    pub indexes: &'static [IndexDecl],
    pub rules: &'static [RuleDecl],
    pub abilities: &'static [AbilitySetDecl],
    pub branches: &'static [BranchRuleDecl],
    pub policies: &'static [BranchPolicyDecl],
    pub observed: &'static [ObservedChannelDecl],
    pub naming: &'static [NamingSchemeDecl],
}

impl ProgramParts {
    /// The indexes declared on entity and record fields.
    pub(crate) fn declared_indexes(&self) -> impl Iterator<Item = &'static IndexDecl> {
        let entities = self.entities.iter().flat_map(|entity| entity.index_decls());
        entities.chain(self.records.iter().flat_map(|record| record.index_decls()))
    }

    pub const fn new() -> Self {
        Self {
            entities: &[],
            records: &[],
            relations: &[],
            actions: &[],
            queries: &[],
            producers: &[],
            indexes: &[],
            rules: &[],
            abilities: &[],
            branches: &[],
            policies: &[],
            observed: &[],
            naming: &[],
        }
    }

    pub const fn entities(self, entities: &'static [EntityDecl]) -> Self {
        Self { entities, ..self }
    }

    pub const fn records(self, records: &'static [RecordDecl]) -> Self {
        Self { records, ..self }
    }

    pub const fn relations(self, relations: &'static [RelationDecl]) -> Self {
        Self { relations, ..self }
    }

    pub const fn actions(self, actions: &'static [ActionDecl]) -> Self {
        Self { actions, ..self }
    }

    pub const fn queries(self, queries: &'static [QueryDecl]) -> Self {
        Self { queries, ..self }
    }

    pub const fn producers(self, producers: &'static [ProducerDecl]) -> Self {
        Self { producers, ..self }
    }

    pub const fn indexes(self, indexes: &'static [IndexDecl]) -> Self {
        Self { indexes, ..self }
    }

    pub const fn rules(self, rules: &'static [RuleDecl]) -> Self {
        Self { rules, ..self }
    }

    /// The domain ability sets queries, grants and conflict rules may use.
    pub const fn abilities(self, abilities: &'static [AbilitySetDecl]) -> Self {
        Self { abilities, ..self }
    }

    /// The protection branches are created with, by name or prefix.
    pub const fn branches(self, branches: &'static [BranchRuleDecl]) -> Self {
        Self { branches, ..self }
    }

    /// The policies branch rules govern their branches by.
    pub const fn policies(self, policies: &'static [BranchPolicyDecl]) -> Self {
        Self { policies, ..self }
    }

    pub const fn observed(self, observed: &'static [ObservedChannelDecl]) -> Self {
        Self { observed, ..self }
    }

    pub const fn naming(self, naming: &'static [NamingSchemeDecl]) -> Self {
        Self { naming, ..self }
    }
}

impl Default for ProgramParts {
    fn default() -> Self {
        Self::new()
    }
}

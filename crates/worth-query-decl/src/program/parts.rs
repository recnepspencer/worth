//! The static declarations a program lists.

use crate::{
    ActionDecl, EntityDecl, IndexDecl, ProducerDecl, QueryDecl, RecordDecl, RelationDecl, RuleDecl,
};

/// Everything a program declares, as `worth_program!` lists it.
#[derive(Clone, Copy, Debug)]
pub struct ProgramParts {
    pub(crate) entities: &'static [EntityDecl],
    pub(crate) records: &'static [RecordDecl],
    pub(crate) relations: &'static [RelationDecl],
    pub(crate) actions: &'static [ActionDecl],
    pub(crate) queries: &'static [QueryDecl],
    pub(crate) producers: &'static [ProducerDecl],
    pub(crate) indexes: &'static [IndexDecl],
    pub(crate) rules: &'static [RuleDecl],
}

impl ProgramParts {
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
}

impl Default for ProgramParts {
    fn default() -> Self {
        Self::new()
    }
}

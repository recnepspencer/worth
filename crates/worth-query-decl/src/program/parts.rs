//! The static declarations a program lists.

use crate::{
    AbilitySetDecl, ActionDecl, BranchPolicyDecl, BranchRuleDecl, EffectDecl, EntityDecl,
    IndexDecl, NamingSchemeDecl, ObservedChannelDecl, PairDecl, PathDecl, ProducerDecl, QueryDecl,
    RecordDecl, RelationDecl, RuleDecl, SettledDecl,
};

/// Everything a program declares, as `worth_program!` lists it. A consumer
/// that lowers a program destructures it without `..`, so a new list is a
/// compile error until every consumer decides what it lowers to.
#[derive(Clone, Copy, Debug)]
// v2-guard: plain-data
pub struct ProgramParts {
    pub settled: &'static [SettledDecl],
    pub path_producers: &'static [PathDecl],
    pub pair_producers: &'static [PairDecl],
    pub entities: &'static [EntityDecl],
    pub records: &'static [RecordDecl],
    pub reaches: &'static [crate::ReachDecl],
    pub topological_ranks: &'static [crate::TopologicalRank],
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
    pub effects: &'static [EffectDecl],
}

// Each declaration list starts empty and has one const builder that
// replaces only that list.
macro_rules! part_builders {
    ($($(#[$doc:meta])* $name:ident: $ty:ty,)*) => {
        pub const fn new() -> Self {
            Self { $($name: &[],)* }
        }

        $(
            $(#[$doc])*
            pub const fn $name(self, $name: &'static [$ty]) -> Self {
                Self { $name, ..self }
            }
        )*
    };
}

impl ProgramParts {
    /// The indexes declared on entity and record fields.
    pub(crate) fn declared_indexes(&self) -> impl Iterator<Item = &'static IndexDecl> {
        let entities = self.entities.iter().flat_map(|entity| entity.index_decls());
        entities.chain(self.records.iter().flat_map(|record| record.index_decls()))
    }

    part_builders! {
        settled: SettledDecl,
        path_producers: PathDecl,
        pair_producers: PairDecl,
        entities: EntityDecl,
        records: RecordDecl,
        reaches: crate::ReachDecl,
        topological_ranks: crate::TopologicalRank,
        relations: RelationDecl,
        actions: ActionDecl,
        queries: QueryDecl,
        producers: ProducerDecl,
        indexes: IndexDecl,
        rules: RuleDecl,
        /// The domain ability sets queries, grants and conflict rules may use.
        abilities: AbilitySetDecl,
        /// The protection branches are created with, by name or prefix.
        branches: BranchRuleDecl,
        /// The policies branch rules govern their branches by.
        policies: BranchPolicyDecl,
        observed: ObservedChannelDecl,
        naming: NamingSchemeDecl,
        /// The messages the program's actions send.
        effects: EffectDecl,
    }
}

impl Default for ProgramParts {
    fn default() -> Self {
        Self::new()
    }
}

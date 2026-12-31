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
    pub folds: &'static [crate::FoldDecl],
    pub reaches: &'static [crate::ReachDecl],
    pub topological_ranks: &'static [crate::TopologicalRank],
    pub relations: &'static [RelationDecl],
    pub actions: &'static [ActionDecl],
    pub queries: &'static [QueryDecl],
    pub producers: &'static [ProducerDecl],
    pub reductions: &'static [crate::ReductionDecl],
    pub indexes: &'static [IndexDecl],
    pub rules: &'static [RuleDecl],
    pub abilities: &'static [AbilitySetDecl],
    pub branches: &'static [BranchRuleDecl],
    pub policies: &'static [BranchPolicyDecl],
    pub observed: &'static [ObservedChannelDecl],
    pub naming: &'static [NamingSchemeDecl],
    pub effects: &'static [EffectDecl],
}

impl ProgramParts {
    /// The indexes declared on entity and record fields.
    pub(crate) fn declared_indexes(&self) -> impl Iterator<Item = &'static IndexDecl> {
        let entities = self.entities.iter().flat_map(|entity| entity.index_decls());
        entities.chain(self.records.iter().flat_map(|record| record.index_decls()))
    }

    pub const EMPTY: Self = Self {
        settled: &[],
        path_producers: &[],
        pair_producers: &[],
        entities: &[],
        records: &[],
        folds: &[],
        reaches: &[],
        topological_ranks: &[],
        relations: &[],
        actions: &[],
        queries: &[],
        producers: &[],
        reductions: &[],
        indexes: &[],
        rules: &[],
        abilities: &[],
        branches: &[],
        policies: &[],
        observed: &[],
        naming: &[],
        effects: &[],
    };
    /// Join one declaration list at compile time. The macro supplies its
    /// exact length. An empty list has no initial value to copy.
    #[doc(hidden)]
    pub const fn concat<T: Copy, const N: usize>(mut lists: &[&[T]]) -> Option<[T; N]> {
        while let [list, rest @ ..] = lists {
            if let [first, ..] = list {
                let mut result = [*first; N];
                let mut remaining = result.as_mut_slice();
                while let [items, tail @ ..] = lists {
                    let (output, after) = remaining.split_at_mut(items.len());
                    output.copy_from_slice(items);
                    remaining = after;
                    lists = tail;
                }
                assert!(remaining.is_empty());
                return Some(result);
            }
            lists = rest;
        }
        None
    }
}

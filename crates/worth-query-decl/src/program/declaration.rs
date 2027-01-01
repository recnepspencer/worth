//! Unified program declaration dispatch: every declared type carries its own
//! kind, host-binding marker, and static descriptor entry so `worth_program!`
//! and `worth_part!` need only one flat `declare: [...]` list.

use crate::decl::{
    AbilitySetDecl, ActionDecl, BranchRuleDecl, EffectDecl, EntityDecl, IndexDecl, ProducerDecl,
    QueryDecl, ReachDecl, RecordDecl, ReductionDecl, RelationDecl, TopologicalRank,
};
use crate::fold::{FoldDecl, FoldRegistry};
use crate::invariant::{BranchPolicyDecl, RuleDecl};
use crate::naming::NamingSchemeDecl;
use crate::observed::ObservedChannelDecl;
use crate::program::{PairDecl, PathDecl, SettledDecl};
use crate::reduction::ReductionRegistry;

/// Marker for declarations that are not auto-installed on `Home::open`
/// (all schema types, and manually wired producers/recipes/cases/bound rules).
pub enum ManualBound {}

/// Marker for fn-attached pure declarations (`#[worth_query_host::producer]`,
/// `::recipe`, `::approval_case`, `::admit`, `::action`) that auto-install on `Home::open`.
pub enum HostBound {}

/// Marker for an action whose approval case `C` is fn-attached and auto-installs
/// on `C` rather than on the action type itself.
pub struct CaseBound<C>(std::marker::PhantomData<C>);

/// Marker combining two auto-install bindings (e.g. an installed action that
/// also carries a fn-attached approval case).
pub struct BothBound<A, B>(std::marker::PhantomData<(A, B)>);

/// Reports whether an approval case type is manually wired or fn-attached.
#[doc(hidden)]
// v2-guard: law-trait
pub trait CaseBinding: 'static {
    type Binding: 'static;
}

/// One tagged declaration descriptor routed at `const` time into [`super::ProgramParts`].
#[derive(Clone, Copy)]
pub enum ProgramEntry {
    None,
    Entity(EntityDecl),
    Settled(SettledDecl),
    PathProducer(PathDecl),
    PairProducer(PairDecl),
    Record(RecordDecl),
    Relation(RelationDecl),
    Reach(ReachDecl),
    Fold(FoldDecl),
    Action(ActionDecl),
    Query(QueryDecl),
    Producer(ProducerDecl),
    Index(IndexDecl),
    Reduction(ReductionDecl),
    Rule(RuleDecl),
    AbilitySet(AbilitySetDecl),
    Branch(BranchRuleDecl),
    Policy(BranchPolicyDecl),
    Naming(NamingSchemeDecl),
    Observed(ObservedChannelDecl),
    Effect(EffectDecl),
}

/// Dispatch only a program's declared, versioned producer refusals to the
/// reader. The host checks disclosure before the reader can decode evidence.
// v2-guard: law-trait
pub trait RefusalReader {
    fn read<W: crate::decl::WorthProducer>(&self) -> Option<String>;
}

/// Implemented by every declaration derive and fn-attached host attribute.
// v2-guard: law-trait
pub trait WorthDeclaration: 'static {
    /// The kind marker (`Entity`, `Action`, `Producer`, ...).
    type Kind: 'static;
    /// [`ManualBound`] or [`HostBound`].
    type Binding: 'static;
    const ENTRY: ProgramEntry;
    #[doc(hidden)]
    fn read_refusal<R: RefusalReader>(_reader: &R) -> Option<String> {
        None
    }

    #[doc(hidden)]
    fn register_reduction<V: ReductionRegistry>(_registry: &mut V) {}
    #[doc(hidden)]
    fn register_fold<V: FoldRegistry>(_registry: &mut V) {}
}

macro_rules! entry_collectors {
    ($(($count:ident, $collect:ident, $variant:ident, $ty:ty);)*) => {$(
        pub const fn $count(mut entries: &[ProgramEntry]) -> usize {
            let mut n = 0;
            while let [entry, rest @ ..] = entries {
                if matches!(entry, ProgramEntry::$variant(_)) {
                    n += 1;
                }
                entries = rest;
            }
            n
        }

        pub const fn $collect<const N: usize>(mut entries: &[ProgramEntry]) -> Option<[$ty; N]> {
            let mut scan = entries;
            let mut first: Option<$ty> = None;
            while let [entry, rest @ ..] = scan {
                if let ProgramEntry::$variant(value) = *entry {
                    first = Some(value);
                    break;
                }
                scan = rest;
            }
            let Some(seed) = first else {
                return None;
            };
            let mut out = [seed; N];
            let mut dst = out.as_mut_slice();
            while let [entry, rest @ ..] = entries {
                if let ProgramEntry::$variant(value) = *entry {
                    if let [slot, tail @ ..] = dst {
                        *slot = value;
                        dst = tail;
                    }
                }
                entries = rest;
            }
            assert!(dst.is_empty());
            Some(out)
        }
    )*};
}

entry_collectors! {
    (count_entities, collect_entities, Entity, EntityDecl);
    (count_settled, collect_settled, Settled, SettledDecl);
    (count_path_producers, collect_path_producers, PathProducer, PathDecl);
    (count_pair_producers, collect_pair_producers, PairProducer, PairDecl);
    (count_records, collect_records, Record, RecordDecl);
    (count_reaches, collect_reaches, Reach, ReachDecl);
    (count_folds, collect_folds, Fold, FoldDecl);
    (count_actions, collect_actions, Action, ActionDecl);
    (count_queries, collect_queries, Query, QueryDecl);
    (count_producers, collect_producers, Producer, ProducerDecl);
    (count_indexes, collect_indexes, Index, IndexDecl);
    (count_reductions, collect_reductions, Reduction, ReductionDecl);
    (count_rules, collect_rules, Rule, RuleDecl);
    (count_abilities, collect_abilities, AbilitySet, AbilitySetDecl);
    (count_branches, collect_branches, Branch, BranchRuleDecl);
    (count_policies, collect_policies, Policy, BranchPolicyDecl);
    (count_naming, collect_naming, Naming, NamingSchemeDecl);
    (count_observed, collect_observed, Observed, ObservedChannelDecl);
    (count_effects, collect_effects, Effect, EffectDecl);
}

/// Counts explicit relations plus every entity's inline foreign-key relations.
pub const fn count_relations(mut entries: &[ProgramEntry]) -> usize {
    let mut n = 0;
    while let [entry, rest @ ..] = entries {
        if matches!(*entry, ProgramEntry::Relation(_)) {
            n += 1;
        } else if let ProgramEntry::Entity(entity) = *entry {
            n += entity.inline_relation_decls().len();
        }
        entries = rest;
    }
    n
}

/// Collects explicit relations plus every entity's inline foreign-key relations.
pub const fn collect_relations<const N: usize>(
    mut entries: &[ProgramEntry],
) -> Option<[RelationDecl; N]> {
    let mut scan = entries;
    let mut first: Option<RelationDecl> = None;
    while let [entry, rest @ ..] = scan {
        if let ProgramEntry::Relation(rel) = *entry {
            first = Some(rel);
            break;
        } else if let ProgramEntry::Entity(entity) = *entry
            && let [rel, ..] = entity.inline_relation_decls()
        {
            first = Some(*rel);
            break;
        }
        scan = rest;
    }
    let Some(seed) = first else {
        return None;
    };
    let mut out = [seed; N];
    let mut dst = out.as_mut_slice();
    while let [entry, rest @ ..] = entries {
        if let ProgramEntry::Relation(rel) = *entry {
            if let [slot, tail @ ..] = dst {
                *slot = rel;
                dst = tail;
            }
        } else if let ProgramEntry::Entity(entity) = *entry {
            let mut rels = entity.inline_relation_decls();
            while let [rel, tail @ ..] = rels {
                if let [slot, dst_tail @ ..] = dst {
                    *slot = *rel;
                    dst = dst_tail;
                }
                rels = tail;
            }
        }
        entries = rest;
    }
    assert!(dst.is_empty());
    Some(out)
}

/// Counts inline `#[worth(rank(...))]` declarations across all entities.
pub const fn count_topological_ranks(mut entries: &[ProgramEntry]) -> usize {
    let mut n = 0;
    while let [entry, rest @ ..] = entries {
        if let ProgramEntry::Entity(entity) = *entry {
            n += entity.topological_rank_decls().len();
        }
        entries = rest;
    }
    n
}

/// Collects inline `#[worth(rank(...))]` declarations across all entities.
pub const fn collect_topological_ranks<const N: usize>(
    mut entries: &[ProgramEntry],
) -> Option<[TopologicalRank; N]> {
    let mut scan = entries;
    let mut first: Option<TopologicalRank> = None;
    while let [entry, rest @ ..] = scan {
        if let ProgramEntry::Entity(entity) = *entry
            && let [rank, ..] = entity.topological_rank_decls()
        {
            first = Some(*rank);
            break;
        }
        scan = rest;
    }
    let Some(seed) = first else {
        return None;
    };
    let mut out = [seed; N];
    let mut dst = out.as_mut_slice();
    while let [entry, rest @ ..] = entries {
        if let ProgramEntry::Entity(entity) = *entry {
            let mut ranks = entity.topological_rank_decls();
            while let [rank, tail @ ..] = ranks {
                if let [slot, dst_tail @ ..] = dst {
                    *slot = *rank;
                    dst = dst_tail;
                }
                ranks = tail;
            }
        }
        entries = rest;
    }
    assert!(dst.is_empty());
    Some(out)
}

/// Counts direct plus included field reads for a `WorthReadSet`.
pub const fn count_read_fields(
    direct: &[crate::row::FieldId],
    mut included: &[&[crate::row::FieldId]],
) -> usize {
    let mut n = direct.len();
    while let [slice, rest @ ..] = included {
        n += slice.len();
        included = rest;
    }
    n
}

/// Flattens direct plus included field reads for a `WorthReadSet`.
pub const fn collect_read_fields<const N: usize>(
    mut direct: &[crate::row::FieldId],
    mut included: &[&[crate::row::FieldId]],
) -> [crate::row::FieldId; N] {
    let mut out = [crate::row::FieldId::new("", 0); N];
    let mut dst = out.as_mut_slice();
    while let [field, rest @ ..] = direct {
        if let [slot, tail @ ..] = dst {
            *slot = *field;
            dst = tail;
        }
        direct = rest;
    }
    while let [slice, rest @ ..] = included {
        let mut s = *slice;
        while let [field, stail @ ..] = s {
            if let [slot, tail @ ..] = dst {
                *slot = *field;
                dst = tail;
            }
            s = stail;
        }
        included = rest;
    }
    assert!(dst.is_empty());
    out
}

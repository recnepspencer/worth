//! Runtime verification that every type-level `Listing<K, D, B>` is installed in `ProgramParts`.

use std::any::{type_name, TypeId};

use super::sealed::Entries;
use super::{
    AbilitySet, Action, Binding, Branch, Effect, Entity, Fold, Index, Listing, Naming, Observed,
    PairProducer, PathProducer, Policy, Producer, ProgramParts, Query, Reach, Record, Reduction,
    Relation, Rule, Seen, Settled, WorthAbilities, WorthAction, WorthBranch, WorthBranchPolicy,
    WorthEntity, WorthFold, WorthIndex, WorthNamingScheme, WorthObservedChannel, WorthPairProducer,
    WorthPathProducer, WorthProducer, WorthQuery, WorthReach, WorthRecord, WorthRelation,
    WorthRule, WorthSettledRow,
};
use crate::decl::EffectDecl;
use crate::observed::ObservedChannelDecl;
use crate::Error;

/// Refuses a listing its program does not install, and a second one of the same declaration.
fn require<K: 'static>(installed: bool, name: &'static str, seen: &mut Seen) -> Result<(), Error> {
    if !installed {
        return Err(Error::invalid(
            name,
            "the program lists this declaration but does not install it",
        ));
    }
    match seen.insert((TypeId::of::<K>(), name)) {
        true => Ok(()),
        false => Err(Error::DuplicateName { name: name.into() }),
    }
}

macro_rules! listed_kinds {
    ($($kind:ident: $law:ident, $list:ident, $decl:ident;)*) => {$(
        impl<D: $law, B> Entries for Listing<$kind, D, B> {
            fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
                require::<$kind>(parts.$list.contains(&D::$decl), D::$decl.name(), seen)
            }
        }
    )*};
}

listed_kinds! {
    Entity: WorthEntity, entities, ENTITY;
    Settled: WorthSettledRow, settled, SETTLED;
    PathProducer: WorthPathProducer, path_producers, PATHS;
    PairProducer: WorthPairProducer, pair_producers, PAIRS;
    Record: WorthRecord, records, RECORD;
    Relation: WorthRelation, relations, RELATION;
    Fold: WorthFold, folds, FOLD;
    Reach: WorthReach, reaches, REACH;
    Action: WorthAction, actions, ACTION;
    Query: WorthQuery, queries, QUERY;
    Naming: WorthNamingScheme, naming, SCHEME;
}

impl<D: WorthAbilities, B> Entries for Listing<AbilitySet, D, B> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        require::<AbilitySet>(
            parts.abilities.contains(&D::ABILITIES),
            D::ABILITIES.namespace(),
            seen,
        )
    }
}

impl<D: WorthBranchPolicy, B> Entries for Listing<Policy, D, B> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        let installed = parts.policies.iter().any(|p| p.name() == D::POLICY.name());
        require::<Policy>(installed, D::POLICY.name(), seen)
    }
}

impl<D: WorthBranch, B> Entries for Listing<Branch, D, B> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        require::<Branch>(parts.branches.contains(&D::RULE), D::RULE.label(), seen)
    }
}

impl<D: 'static, B> Entries for Listing<Binding, D, B> {
    fn installed(_parts: &ProgramParts, _seen: &mut Seen) -> Result<(), Error> {
        Ok(())
    }
}

impl<D: WorthObservedChannel, B> Entries for Listing<Observed, D, B> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        let channel = ObservedChannelDecl::of::<D>();
        require::<Observed>(parts.observed.contains(&channel), channel.name(), seen)
    }
}

impl<D: WorthRule, B> Entries for Listing<Rule, D, B> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        let mut rules = parts.rules.iter();
        let installed = rules.any(|rule| rule.listed_as() == Some(TypeId::of::<D>()));
        require::<Rule>(installed, D::RULE.name(), seen)
    }
}

impl<D: WorthProducer, B> Entries for Listing<Producer, D, B> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        let decl = D::PRODUCER;
        if !decl.hands_over::<D::Output>() {
            return Err(Error::invalid(
                decl.name(),
                "the producer's output is not its declaration's",
            ));
        }
        require::<Producer>(parts.producers.contains(&decl), decl.name(), seen)
    }
}

impl<D: 'static, B> Entries for Listing<Effect, D, B> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        let installed = parts.effects.contains(&EffectDecl::of::<D>());
        require::<D>(installed, type_name::<D>(), seen)
    }
}

impl<R: crate::reduction::WorthReduction, B> Entries for Listing<Reduction, R, B> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        require::<Reduction>(
            parts
                .reductions
                .contains(&crate::decl::ReductionDecl::of::<R>()),
            R::NAME,
            seen,
        )
    }
}

impl<I: WorthIndex, B> Entries for Listing<Index, I, B> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        use crate::row::WorthRow;
        let index = I::INDEX;
        let settled = parts.settled.iter().any(|row| row.name() == index.on());
        let typed = TypeId::of::<<I::On as WorthRow>::Kind>() == TypeId::of::<Settled>();
        let present =
            parts.indexes.contains(&index) || parts.declared_indexes().any(|d| *d == index);
        require::<Index>(
            present && I::On::ROW_NAME == index.on() && typed == settled,
            index.name(),
            seen,
        )
    }
}

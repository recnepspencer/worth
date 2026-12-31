//! The one way [`Declares`] is decided: a program's type-level list of what
//! it declares. `worth_program!` and `worth_part!` write the place of every
//! declaration in it. Only this module decides that a place holds a
//! declaration, so a place claimed by hand proves nothing, and
//! [`ProgramDecl::of`] refuses a list naming what the program's parts do
//! not install.

use std::any::{type_name, TypeId};
use std::collections::BTreeSet;
use std::marker::PhantomData;

use super::kind::{
    Action, Effect, Entity, Fold, Index, Naming, Observed, PairProducer, PathProducer, Producer,
    Query, Reach, Record, Relation, Rule, Settled,
};
use super::{ProgramDecl, ProgramParts, ProgramScope, WorthProgram};
use crate::{
    decl::EffectDecl, observed::ObservedChannelDecl, Error, WorthAction, WorthEntity, WorthFold,
    WorthIndex, WorthNamingScheme, WorthObservedChannel, WorthPairProducer, WorthPathProducer,
    WorthProducer, WorthQuery, WorthReach, WorthRecord, WorthRelation, WorthRule, WorthSettledRow,
};

/// The program `Self` declares `D` as a `K`: [`Entity`], [`Record`],
/// [`Relation`], [`Action`], [`Query`], [`Producer`], [`Index`], [`Rule`],
/// [`Naming`], [`Observed`] or [`Effect`], one per `worth_program!` list.
/// Every typed host operation is bounded by the kind it uses, so naming an
/// undeclared row, or a type listed only as another kind, is a compile
/// error. A bound on it is proof that the program installs `D`: no crate
/// can implement it, only list `D` in the program.
///
/// ```
/// # use worth_query_decl::*;
/// # #[derive(WorthEntity)]
/// # #[worth(name = "cell.body")]
/// # pub struct Body { pub volume: i64 }
/// # pub struct Closed;
/// # impl WorthInvariant for Closed {
/// #     const NAME: &'static str = "cell.closed";
/// #     type Entity = Body;
/// #     fn prepare_scope(_: ChangedKey<'_, Body>) -> Scope<Body> { Scope::table() }
/// #     fn check(_: &Scope<Body>, _: ScopeRows<'_, Body>) -> Result<(), Violation> { Ok(()) }
/// # }
/// worth_program! {
///     pub struct Cells;
///     name: "cell.program", entities: [Body], rules: [Closed],
///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
/// }
/// fn keeps_cells_closed<P: Declares<Rule, Closed>>() {}
/// keeps_cells_closed::<Cells>();
/// ```
///
/// The same rule left out of the list cannot be claimed:
///
/// ```compile_fail,E0277
/// # use worth_query_decl::*;
/// # #[derive(WorthEntity)]
/// # #[worth(name = "cell.body")]
/// # pub struct Body { pub volume: i64 }
/// # pub struct Closed;
/// # impl WorthInvariant for Closed {
/// #     const NAME: &'static str = "cell.closed";
/// #     type Entity = Body;
/// #     fn prepare_scope(_: ChangedKey<'_, Body>) -> Scope<Body> { Scope::table() }
/// #     fn check(_: &Scope<Body>, _: ScopeRows<'_, Body>) -> Result<(), Violation> { Ok(()) }
/// # }
/// worth_program! {
///     pub struct Cells;
///     name: "cell.program", entities: [Body],
///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
/// }
/// impl Declares<Rule, Closed> for Cells {}
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not declare `{D}` as `{K}`",
    label = "not declared as `{K}` by this program",
    note = "add `{D}` to the worth_program! list of kind `{K}`; a listing in another list declares another kind"
)]
// v2-guard: law-trait
pub trait Declares<K, D>: sealed::Holds<K, D> {}

impl<P: sealed::Holds<K, D>, K, D> Declares<K, D> for P {}

/// The declarations a check of the list has met, by kind and name.
type Seen = BTreeSet<(TypeId, &'static str)>;

/// One entry of a program's list: `D`, declared as a `K`.
#[doc(hidden)]
pub struct Listing<K, D>(PhantomData<fn() -> (K, D)>);

/// A place in a program's list: sixteen blocks of sixteen rows of sixteen
/// entries, so no lookup is deeper than three steps.
#[doc(hidden)]
pub struct Place<const BLOCK: usize, const ROW: usize, const ENTRY: usize>;

/// Claimed owner and position. A part can implement this for every
/// containing scope because the declaration itself is local to its crate.
/// A flat program names a concrete `P`, so even foreign types can be listed.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{P}` does not declare `{Self}` as `{K}`",
    label = "not declared as `{K}` by this scope",
    note = "list `{Self}` as `{K}` directly or include its part"
)]
// v2-guard: law-trait
pub trait ListedIn<P, K> {
    type Part: ProgramScope;
    type At;
}

/// One entry in the list of visible scopes.
#[doc(hidden)]
pub struct Member<M>(PhantomData<M>);

/// A claimed position, checked against the scope's actual list.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not contain `{M}`",
    note = "add `{M}` to `parts:` in worth_program! or `uses:` in worth_part!"
)]
// v2-guard: law-trait
pub trait PartAt<M> {
    type At;
}

impl<M: ProgramScope> PartAt<M> for M {
    type At = Place<0, 0, 0>;
}

/// The scope includes `M` directly. A part sees itself and its `uses`,
/// while a program must include every dependency explicitly.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not contain `{M}`",
    note = "add `{M}` to `parts:` in worth_program! or `uses:` in worth_part!"
)]
// v2-guard: law-trait
pub trait Contains<M>: ProgramScope + sealed::Has<M> {}

impl<P: ProgramScope + sealed::Has<M>, M> Contains<M> for P {}

pub(super) mod sealed {
    use super::{
        Contains, Error, ListedIn, Listing, Member, PartAt, Place, ProgramParts, ProgramScope, Seen,
    };

    // v2-guard: law-trait
    pub trait Has<M> {}

    impl<P: ProgramScope + PartAt<M>, M> Has<M> for P where P::Parts: Lookup<P::At, Entry = Member<M>> {}

    // v2-guard: law-trait
    pub trait Holds<K, D> {}

    impl<P, K, D> Holds<K, D> for P
    where
        D: ListedIn<P, K>,
        P: Contains<D::Part>,
        <D::Part as ProgramScope>::Declared: Lookup<D::At, Entry = Listing<K, D>>,
    {
    }

    /// Every member of a part's scope must be present in the program.
    // v2-guard: law-trait
    pub trait Included<P> {}
    impl<P> Included<P> for () {}
    impl<P: Contains<M>, M> Included<P> for Member<M> {}

    /// Check the dependencies of each member, without following them
    /// recursively or installing any declaration twice.
    // v2-guard: law-trait
    pub trait Complete<P> {}
    impl<P> Complete<P> for () {}
    impl<P, M: ProgramScope<Parts: Included<P>>> Complete<P> for Member<M> {}

    // v2-guard: law-trait
    pub trait Lookup<At> {
        type Entry;
    }

    impl<L, const B: usize, const R: usize, const E: usize> Lookup<Place<B, R, E>> for L
    where
        L: Nth<B, Is: Nth<R, Is: Nth<E>>>,
    {
        type Entry = <<L::Is as Nth<R>>::Is as Nth<E>>::Is;
    }

    // v2-guard: law-trait
    pub trait Nth<const N: usize> {
        type Is;
    }

    // Distinguish the two levels even for handwritten scopes. A declaration
    // list cannot contain a member and recurse into its own installation.
    pub enum Declarations {}
    pub enum Members {}

    /// A list, or a part of one, every entry of which can be looked for in
    /// the parts a home installs.
    // v2-guard: law-trait
    pub trait Entries<Level = Declarations> {
        fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error>;
    }
}

use sealed::{Complete, Entries, Included, Nth};

impl<M: ProgramScope> Entries<sealed::Members> for Member<M> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        M::Declared::installed(parts, seen)
    }
}

impl<Level> Entries<Level> for () {
    fn installed(_: &ProgramParts, _: &mut Seen) -> Result<(), Error> {
        Ok(())
    }
}

macro_rules! nth {
    ($n:literal $entry:ident of ($($all:ident)*)) => {
        impl<$($all),*> Nth<$n> for ($($all,)*) {
            type Is = $entry;
        }
    };
}

macro_rules! tuple {
    ($all:tt: $($n:literal $entry:ident,)*) => {
        $(nth!($n $entry of $all);)*
        impl<Scope, $($entry: Included<Scope>),*> Included<Scope> for ($($entry,)*) {}
        impl<Scope, $($entry: Complete<Scope>),*> Complete<Scope> for ($($entry,)*) {}
        impl<Level, $($entry: Entries<Level>),*> Entries<Level> for ($($entry,)*) {
            fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
                $($entry::installed(parts, seen)?;)*
                Ok(())
            }
        }
    };
}

tuple! { (A): 0 A, }
tuple! { (A B): 0 A, 1 B, }
tuple! {
    (A B C D E F G H I J K L M N O P):
    0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H, 8 I, 9 J, 10 K, 11 L, 12 M, 13 N, 14 O, 15 P,
}

/// Refuses a listing its program does not install, and a second one of the
/// same declaration: each declaration is installed for one type, so no
/// same-named twin of a declared type is declared too.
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
        impl<D: $law> Entries for Listing<$kind, D> {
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

impl<D: WorthObservedChannel> Entries for Listing<Observed, D> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        let channel = ObservedChannelDecl::of::<D>();
        require::<Observed>(parts.observed.contains(&channel), channel.name(), seen)
    }
}

/// A rule is its type: one of the same name and entity may check nothing.
impl<D: WorthRule> Entries for Listing<Rule, D> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        let mut rules = parts.rules.iter();
        let installed = rules.any(|rule| rule.listed_as() == Some(TypeId::of::<D>()));
        require::<Rule>(installed, D::RULE.name(), seen)
    }
}

/// Typed reads resolve a producer's own name and decode its own output, so
/// both are those of the declaration installed for it.
impl<D: WorthProducer> Entries for Listing<Producer, D> {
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

/// An effect is its type and has no name to share.
impl<D: 'static> Entries for Listing<Effect, D> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        let installed = parts.effects.contains(&EffectDecl::of::<D>());
        require::<D>(installed, type_name::<D>(), seen)
    }
}

impl ProgramDecl {
    /// The whole program `P`, lowered to schema descriptors and checked:
    /// every reference resolves, every law holds, every filter admits, and
    /// everything `P` [declares](Declares) is installed.
    pub fn of<P: WorthProgram>() -> Result<Self, Error> {
        let program = ProgramDecl::assemble(P::NAME, P::VERSION, &P::PARTS)?;
        program.installs::<P>()?;
        Ok(program)
    }

    /// Refuses `Q` unless everything it [declares](Declares) is installed
    /// here, so a home of this program can be used as one of `Q`.
    pub fn installs<Q: WorthProgram>(&self) -> Result<(), Error> {
        Q::Parts::installed(self.parts(), &mut Seen::new())
    }
}

impl<R: crate::WorthReduction> Entries for Listing<crate::Reduction, R> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        require::<crate::Reduction>(
            parts
                .reductions
                .contains(&crate::decl::ReductionDecl::of::<R>()),
            R::NAME,
            seen,
        )
    }
}

impl<I: WorthIndex> Entries for Listing<Index, I> {
    fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
        use crate::WorthRow;
        let index = I::INDEX;
        let settled = parts.settled.iter().any(|row| row.name() == index.on());
        let typed = TypeId::of::<<I::On as WorthRow>::Kind>() == TypeId::of::<Settled>();
        require::<Index>(
            parts.indexes.contains(&index) && I::On::ROW_NAME == index.on() && typed == settled,
            index.name(),
            seen,
        )
    }
}

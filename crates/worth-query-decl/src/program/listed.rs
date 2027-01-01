//! The one way [`Declares`] is decided: a program's type-level list of what
//! it declares. `worth_program!` and `worth_part!` write the place of every
//! declaration in it. Only this module decides that a place holds a
//! declaration, so a place claimed by hand proves nothing, and
//! [`ProgramDecl::of`] refuses a list naming what the program's parts do
//! not install.

use std::any::TypeId;
use std::collections::BTreeSet;
use std::marker::PhantomData;

mod entries;

use super::declaration::ManualBound;
use super::kind::{
    AbilitySet, Action, Binding, Branch, Effect, Entity, Fold, Index, Naming, Observed,
    PairProducer, PathProducer, Policy, Producer, Query, Reach, Record, Reduction, Relation, Rule,
    Settled,
};
use super::{ProgramDecl, ProgramParts, ProgramScope, WorthProgram};
use crate::{
    decl::{
        WorthAbilities, WorthAction, WorthBranch, WorthEntity, WorthIndex, WorthNamingScheme,
        WorthProducer, WorthQuery, WorthReach, WorthRecord, WorthRelation,
    },
    fold::WorthFold,
    invariant::{WorthBranchPolicy, WorthRule},
    observed::WorthObservedChannel,
    program::{WorthPairProducer, WorthPathProducer, WorthSettledRow},
    Error,
};

/// The program `Self` declares `D` as a `K`. Every typed host operation is
/// bounded by the kind it uses, so naming an undeclared row or a type listed
/// only as another kind is a compile error.
///
/// ```
/// # use worth_query_decl::lowering::{Declares, Rule};
/// # use worth_query_decl::*;
/// # #[derive(WorthEntity)]
/// # #[worth(name = "cell.body")]
/// # pub struct Body { pub volume: i64 }
/// # #[worth_query_decl::invariant(name = "cell.closed", on = Body, as = Closed)]
/// # pub fn closed(_: ScopeRows<'_, Body>) -> Result<(), Violation> { Ok(()) }
/// worth_program! {
///     pub struct Cells;
///     name: "cell.program",
///     declare: [Body, Closed],
///     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
/// }
/// fn keeps_cells_closed<P: Declares<Rule, Closed>>() {}
/// keeps_cells_closed::<Cells>();
/// ```
///
/// The same rule left out of the list cannot be claimed:
///
/// ```compile_fail,E0277
/// # use worth_query_decl::lowering::{Declares, Rule};
/// # use worth_query_decl::*;
/// # #[derive(WorthEntity)]
/// # #[worth(name = "cell.body")]
/// # pub struct Body { pub volume: i64 }
/// # #[worth_query_decl::invariant(name = "cell.closed", on = Body, as = Closed)]
/// # pub fn closed(_: ScopeRows<'_, Body>) -> Result<(), Violation> { Ok(()) }
/// worth_program! {
///     pub struct Cells;
///     name: "cell.program",
///     declare: [Body],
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

/// One entry of a program's list: `D`, declared as a `K`, with host-binding marker `B`.
#[doc(hidden)]
pub struct Listing<K, D, B = ManualBound>(PhantomData<fn() -> (K, D, B)>);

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

/// An inline index handle generated on entity `E`: automatically declared as
/// [`Index`] in every program or part that declares `E`.
#[doc(hidden)]
// v2-guard: law-trait
pub trait InlineIndexOf<E: WorthEntity>: WorthIndex<On = E> {}

/// An inline foreign-key relation generated on entity `E`: automatically
/// declared as [`Relation`] in every program or part that declares `E`.
#[doc(hidden)]
// v2-guard: law-trait
pub trait InlineRelationOf<E: WorthEntity>: WorthRelation<From = E> {}

/// The edit occupies the listing of its declaring entity or relation.
#[doc(hidden)]
// v2-guard: law-trait
pub trait InlineEdit<K, R> {}
pub(super) mod sealed {
    use super::{
        Contains, Entity, Error, Index, InlineIndexOf, InlineRelationOf, ListedIn, Listing, Member,
        PartAt, Place, ProgramParts, ProgramScope, Relation, Seen, WorthEntity,
    };

    // v2-guard: law-trait
    pub trait Has<M> {}

    impl<P: ProgramScope + PartAt<M>, M> Has<M> for P where P::Parts: Lookup<P::At, Entry = Member<M>> {}

    // v2-guard: law-trait
    pub trait OwnedListing<K, D> {}

    impl<E, A: super::InlineEdit<Entity, E>, B> OwnedListing<crate::program::Action, A>
        for Listing<Entity, E, B>
    {
    }
    impl<R, A: super::InlineEdit<Relation, R>, B> OwnedListing<crate::program::Action, A>
        for Listing<Relation, R, B>
    {
    }
    impl<K, D, B> OwnedListing<K, D> for Listing<K, D, B> {}
    impl<E: WorthEntity, I: InlineIndexOf<E>, B> OwnedListing<Index, I> for Listing<Entity, E, B> {}
    impl<E: WorthEntity, R: InlineRelationOf<E>, B> OwnedListing<Relation, R>
        for Listing<Entity, E, B>
    {
    }

    // v2-guard: law-trait
    pub trait Holds<K, D> {}

    impl<P, K, D> Holds<K, D> for P
    where
        D: ListedIn<P, K>,
        P: Contains<D::Part>,
        <D::Part as ProgramScope>::Declared: Lookup<D::At>,
        <<D::Part as ProgramScope>::Declared as Lookup<D::At>>::Entry: OwnedListing<K, D>,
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

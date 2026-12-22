//! The one way [`Declares`] is decided: a program's type-level list of what
//! it declares. `worth_program!` writes the list and the place of every
//! declaration in it. Only this module decides that a place holds a
//! declaration, so a place claimed by hand proves nothing, and
//! [`ProgramDecl::of`] refuses a list naming what the program's parts do
//! not install.

use std::any::TypeId;
use std::collections::BTreeSet;
use std::marker::PhantomData;

use super::kind::{
    Action, Effect, Entity, Index, Naming, Observed, Producer, Query, Record, Relation, Rule,
};
use super::{ProgramDecl, ProgramParts, WorthProgram};
use crate::{
    Error, ObservedChannelDecl, WorthAction, WorthEntity, WorthIndex, WorthNamingScheme,
    WorthObservedChannel, WorthProducer, WorthQuery, WorthRecord, WorthRelation, WorthRule,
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
/// # #[derive(WorthSchema)]
/// # #[worth(entity = "cell.body")]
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
/// # #[derive(WorthSchema)]
/// # #[worth(entity = "cell.body")]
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

/// Where the program's list has `D` as a `K`. `worth_program!` writes it;
/// a place that holds another entry declares nothing.
#[doc(hidden)]
// v2-guard: law-trait
pub trait Listed<K, D> {
    type At;
    /// `D`, or [`Unnamed`] for a `priv` entry.
    type Named;
}

/// What a list calls a type less visible than its program, which a public
/// associated type must not name.
#[doc(hidden)]
pub enum Unnamed {}

/// `worth_program!` implements it for each `priv` entry. Only the crate
/// that owns a type can, so only it can declare the type unnamed, and a
/// rule another crate asks a program to install is always named.
#[doc(hidden)]
// v2-guard: law-trait
pub trait CratePrivate {}

pub(super) mod sealed {
    use super::{
        CratePrivate, Error, Listed, Listing, Place, ProgramParts, Seen, Unnamed, WorthProgram,
    };

    /// The program's list holds `D` as a `K` at the place claimed for it.
    // v2-guard: law-trait
    pub trait Holds<K, D> {}

    impl<P, K, D> Holds<K, D> for P
    where
        P: WorthProgram + Listed<K, D, Named: Names<D>>,
        P::Declared: Lookup<P::At, Entry = Listing<K, P::Named>>,
    {
    }

    /// What a list may call `D`.
    // v2-guard: law-trait
    pub trait Names<D> {}

    impl<D> Names<D> for D {}
    impl<D: CratePrivate> Names<D> for Unnamed {}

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

    /// A list, or a part of one, every entry of which can be looked for in
    /// the parts a home installs.
    // v2-guard: law-trait
    pub trait Entries {
        fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error>;
    }
}

use sealed::{Entries, Nth};

impl Entries for () {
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

macro_rules! sixteen {
    ($all:tt: $($n:literal $entry:ident,)*) => {
        $(nth!($n $entry of $all);)*
        impl<$($entry: Entries),*> Entries for ($($entry,)*) {
            fn installed(parts: &ProgramParts, seen: &mut Seen) -> Result<(), Error> {
                $($entry::installed(parts, seen)?;)*
                Ok(())
            }
        }
    };
}

sixteen! {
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
    Record: WorthRecord, records, RECORD;
    Relation: WorthRelation, relations, RELATION;
    Action: WorthAction, actions, ACTION;
    Query: WorthQuery, queries, QUERY;
    Producer: WorthProducer, producers, PRODUCER;
    Index: WorthIndex, indexes, INDEX;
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

macro_rules! unnamed {
    ($($kind:ident)*) => {$(
        /// What the parts hold for it, only the program's own crate can say.
        impl Entries for Listing<$kind, Unnamed> {
            fn installed(_: &ProgramParts, _: &mut Seen) -> Result<(), Error> {
                Ok(())
            }
        }
    )*};
}

unnamed!(Entity Record Relation Action Query Producer Index Rule Naming Observed);

/// An effect is only sent, so a home installs nothing for it.
impl<D> Entries for Listing<Effect, D> {
    fn installed(_: &ProgramParts, _: &mut Seen) -> Result<(), Error> {
        Ok(())
    }
}

impl ProgramDecl {
    /// The whole program `P`, lowered to schema descriptors and checked:
    /// every reference resolves, every law holds, every filter admits, and
    /// everything `P` [declares](Declares) is installed.
    pub fn of<P: WorthProgram>() -> Result<Self, Error> {
        let program = ProgramDecl::assemble(P::NAME, P::VERSION, &P::PARTS)?;
        P::Declared::installed(&P::PARTS, &mut Seen::new())?;
        Ok(program)
    }
}

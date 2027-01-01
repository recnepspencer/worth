//! Static auto-installation for fn-attached pure host declarations
//! (`#[worth_query_host::settle]`, `::question`, `::read`, `::admit`).
//!
//! `worth_program!` marks each listing in `ProgramScope::Declared` with either
//! `ManualBound` (no-op) or `HostBound` (calls `D::install(builder)`). Walking
//! `P::Parts` monomorphizes every auto-install statically at `Home::open` with
//! zero dynamic dispatch and zero global state.

use worth_query_decl::__macro::{BothBound, HostBound, Listing, ManualBound, Member, ReviewBound};
use worth_query_decl::lowering::ProgramScope;
use worth_query_decl::WorthProgram;

use crate::HomeBuilder;
use worth_query_decl::__macro::ReadBound;
use worth_query_decl::lowering::{Declares, Producer};
use worth_query_host::Read;
impl<P: WorthProgram + Declares<Producer, Q>, Q: Read<P>> InstallEntries<P>
    for Listing<Producer, Q, ReadBound>
{
    fn install_entries(builder: HomeBuilder<P>) -> HomeBuilder<P> {
        builder.bind_recipe::<Q>(|r, q| r.answer_read(q))
    }
}

/// Implemented by fn-attached pure host declarations so [`HomeBuilder::open`](crate::HomeBuilder::open)
/// installs them automatically without manual builder wiring.
// v2-guard: law-trait
pub trait AutoInstall<P: WorthProgram>: 'static {
    fn install(builder: HomeBuilder<P>) -> HomeBuilder<P>;
}

/// Walks one declaration list (or tuple node) and installs every `HostBound` entry.
#[doc(hidden)]
// v2-guard: law-trait
pub trait InstallEntries<P: WorthProgram> {
    fn install_entries(builder: HomeBuilder<P>) -> HomeBuilder<P>;
}

/// Walks a program's `Parts` list and installs every `HostBound` entry across the
/// program and all its `worth_part!` scopes.
#[doc(hidden)]
// v2-guard: law-trait
pub trait InstallParts<P: WorthProgram> {
    fn install_parts(builder: HomeBuilder<P>) -> HomeBuilder<P>;
}

impl<P: WorthProgram> InstallEntries<P> for () {
    #[inline]
    fn install_entries(builder: HomeBuilder<P>) -> HomeBuilder<P> {
        builder
    }
}

impl<P: WorthProgram> InstallParts<P> for () {
    #[inline]
    fn install_parts(builder: HomeBuilder<P>) -> HomeBuilder<P> {
        builder
    }
}

impl<P: WorthProgram, K, D> InstallEntries<P> for Listing<K, D, ManualBound> {
    #[inline]
    fn install_entries(builder: HomeBuilder<P>) -> HomeBuilder<P> {
        builder
    }
}

impl<P: WorthProgram, K, D: AutoInstall<P>> InstallEntries<P> for Listing<K, D, HostBound> {
    #[inline]
    fn install_entries(builder: HomeBuilder<P>) -> HomeBuilder<P> {
        D::install(builder)
    }
}

impl<P, A> InstallEntries<P> for Listing<worth_query_decl::lowering::Action, A, ReviewBound>
where
    P: WorthProgram + Declares<Producer, A::Review>,
    A: worth_query_decl::lowering::Approves,
    A::Review: Read<P>,
{
    fn install_entries(mut builder: HomeBuilder<P>) -> HomeBuilder<P> {
        let cases = &mut builder.bindings().installed.cases;
        let name = A::ACTION.name();
        let review=<worth_query_host::Home<P> as worth_query_runtime::RuntimeCaseBuilder<P,A>>::build_review();
        if cases.producers.insert(name, (A::ACTION, review)).is_some() {
            cases.invalid = Some(name);
        }
        builder
    }
}

impl<P: WorthProgram, K, D, B1, B2> InstallEntries<P> for Listing<K, D, BothBound<B1, B2>>
where
    Listing<K, D, B1>: InstallEntries<P>,
    Listing<K, D, B2>: InstallEntries<P>,
{
    #[inline]
    fn install_entries(builder: HomeBuilder<P>) -> HomeBuilder<P> {
        let builder = Listing::<K, D, B1>::install_entries(builder);
        Listing::<K, D, B2>::install_entries(builder)
    }
}

impl<P: WorthProgram, M: ProgramScope> InstallParts<P> for Member<M>
where
    M::Declared: InstallEntries<P>,
{
    #[inline]
    fn install_parts(builder: HomeBuilder<P>) -> HomeBuilder<P> {
        M::Declared::install_entries(builder)
    }
}

macro_rules! install_tuple {
    ($($entry:ident),+) => {
        impl<P: WorthProgram, $($entry: InstallEntries<P>),+> InstallEntries<P> for ($($entry,)+) {
            #[inline]
            fn install_entries(builder: HomeBuilder<P>) -> HomeBuilder<P> {
                $(let builder = $entry::install_entries(builder);)+
                builder
            }
        }
        impl<P: WorthProgram, $($entry: InstallParts<P>),+> InstallParts<P> for ($($entry,)+) {
            #[inline]
            fn install_parts(builder: HomeBuilder<P>) -> HomeBuilder<P> {
                $(let builder = $entry::install_parts(builder);)+
                builder
            }
        }
    };
}

install_tuple!(A);
install_tuple!(A, B);
install_tuple!(A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, Q);

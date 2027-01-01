//! Static auto-installation for fn-attached pure host declarations
//! (`#[worth_query_host::settle]`, `::question`, `::approval_case`, `::admit`).
//!
//! `worth_program!` marks each listing in `ProgramScope::Declared` with either
//! `ManualBound` (no-op) or `HostBound` (calls `D::install(builder)`). Walking
//! `P::Parts` monomorphizes every auto-install statically at `Home::open` with
//! zero dynamic dispatch and zero global state.

use worth_query_decl::__macro::{BothBound, CaseBound, HostBound, Listing, ManualBound, Member};
use worth_query_decl::lowering::ProgramScope;
use worth_query_decl::WorthProgram;

use crate::HomeBuilder;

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

impl<P: WorthProgram, K, D, C: AutoInstall<P>> InstallEntries<P> for Listing<K, D, CaseBound<C>> {
    #[inline]
    fn install_entries(builder: HomeBuilder<P>) -> HomeBuilder<P> {
        C::install(builder)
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

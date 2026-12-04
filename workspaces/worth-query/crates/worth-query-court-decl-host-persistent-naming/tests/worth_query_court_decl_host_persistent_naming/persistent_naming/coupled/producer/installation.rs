//! Selects the installed pieces producers for each naming fixture.
use super::*;
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(super) enum PiecesProducers {
    Independent,
    SourceOwned,
    Observing,
}

thread_local! {
    static PRODUCERS: Cell<PiecesProducers> = const { Cell::new(PiecesProducers::Independent) };
}

pub(super) fn with_producers<T>(producers: PiecesProducers, open: impl FnOnce() -> T) -> T {
    struct Restore<'a>(&'a Cell<PiecesProducers>, PiecesProducers);
    impl Drop for Restore<'_> {
        fn drop(&mut self) {
            self.0.set(self.1);
        }
    }

    PRODUCERS.with(|installing| {
        let _restore = Restore(installing, installing.replace(producers));
        open()
    })
}

pub(super) fn contracts(
    contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    macro_rules! register {
        ($initial:ty, $preserve:ty) => {{
            contracts.producer::<$initial>()?;
            contracts.producer::<$preserve>()?;
            contracts.conditional::<initial::Readiness<$initial>>()?;
            contracts.conditional::<preserve::Readiness<$preserve>>()?;
            Ok(())
        }};
    }
    match PRODUCERS.with(Cell::get) {
        PiecesProducers::SourceOwned => {
            register!(initial::SourceOwned, preserve::SourceOwned)
        }
        PiecesProducers::Independent => {
            register!(initial::Producer, preserve::Producer)
        }
        PiecesProducers::Observing => before_reads::contracts(contracts),
    }
}

pub(super) fn install(
    setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    macro_rules! install {
        ($initial:ty, $preserve:ty) => {{
            setup.producer::<$initial>(initial::Provider)?;
            setup.producer::<$preserve>(preserve::Provider)?;
            setup.conditional::<initial::Readiness<$initial>>(())?;
            setup.conditional::<preserve::Readiness<$preserve>>(())
        }};
    }
    match PRODUCERS.with(Cell::get) {
        PiecesProducers::SourceOwned => {
            install!(initial::SourceOwned, preserve::SourceOwned)
        }
        PiecesProducers::Independent => {
            install!(initial::Producer, preserve::Producer)
        }
        PiecesProducers::Observing => before_reads::install(setup),
    }
}

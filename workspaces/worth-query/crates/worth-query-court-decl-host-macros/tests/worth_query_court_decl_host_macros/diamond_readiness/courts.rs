//! What a demand for the sheet evaluates, counted by declared identity.
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationOutputDemandProgress as Progress, OperationWorkLedger,
};

use super::panel::Resize;
use super::producer::*;
use super::program::{PanelProgram, SheetGraph, PANEL, WIDTH};
use super::readiness::BothOutputs;
use super::schema::*;
use super::Workshop;

impl Workshop {
    fn resize(&self, width: u64) -> OperationWorkLedger<PanelSchema> {
        let panel = PANEL;
        let resized = self.session().with_work_ledger();
        resized.run(Resize { panel, width }).unwrap().1
    }

    /// Settles the panel's sheet, answering what that evaluated.
    fn cut(&self) -> OperationWorkLedger<PanelSchema> {
        let counted = self.session().with_work_ledger();
        let ((), ledger) = counted.record(|session| {
            let mut demand = session
                .request(&session.fresh_scope())
                .demand(SheetDemand(PANEL))
                .start_in_program::<PanelProgram, SheetGraph>(self.home.runtime())
                .expect("the sheet demand is admitted")
                .into_continuation();
            let settled = (0..16).any(|_| {
                let progress = session.compute().advance_demand(&mut demand).unwrap();
                matches!(progress, Progress::Settled(_))
            });
            assert!(settled, "the sheet demand settles");
            demand.close();
        });
        ledger
    }

    fn sheet(&self) -> (u64, u64) {
        let rows = self.session().query(ReadSheet { panel: PANEL }).unwrap();
        let [sheet] = rows.as_slice() else {
            panic!("one sheet per panel: {rows:?}");
        };
        (sheet.area, sheet.perimeter)
    }
}

type FirstReady = BothOutputs<FirstCutProducer>;
type RecutReady = BothOutputs<RecutProducer>;

/// Runs and readiness evaluations of the first cut, then of the recut.
fn evals(ledger: &OperationWorkLedger<PanelSchema>) -> [(u64, u64); 2] {
    [
        (
            ledger.producer_evals::<FirstCutProducer>(),
            ledger.signal_node_evals::<FirstReady>(),
        ),
        (
            ledger.producer_evals::<RecutProducer>(),
            ledger.signal_node_evals::<RecutReady>(),
        ),
    ]
}

#[test]
fn a_readiness_both_of_whose_inputs_moved_is_evaluated_once() {
    let workshop = Workshop::open();
    assert_eq!(evals(&workshop.cut()), [(1, 1), (0, 0)]);
    assert_eq!(workshop.sheet(), (WIDTH * WIDTH, 4 * WIDTH));

    // Each recut moves both inputs of the next one's readiness.
    for width in [5, 6, 7] {
        assert_eq!(evals(&workshop.resize(width)), [(0, 0), (0, 0)]);
        assert_eq!(evals(&workshop.cut()), [(0, 0), (1, 1)]);
        assert_eq!(workshop.sheet(), (width * width, 4 * width));
    }
}

#[test]
fn a_write_that_changes_nothing_evaluates_nothing_further_down() {
    let workshop = Workshop::open();
    workshop.cut();
    workshop.resize(9);
    workshop.cut();

    workshop.resize(9);
    assert_eq!(evals(&workshop.cut()), [(0, 0), (0, 0)]);
    assert_eq!(workshop.sheet(), (81, 36));
}

#[test]
fn a_producer_whose_input_returns_to_what_it_was_is_cut_off() {
    let workshop = Workshop::open();
    workshop.cut();
    workshop.resize(9);
    workshop.cut();

    workshop.resize(5);
    workshop.resize(9);
    let ledger = workshop.cut();
    assert_eq!(
        ledger.producer_early_cutoffs::<RecutProducer>(),
        1,
        "{ledger:?}"
    );
    assert_eq!(ledger.producer_evals::<RecutProducer>(), 0);
    assert_eq!(workshop.sheet(), (81, 36));
}

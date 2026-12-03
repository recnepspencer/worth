//! What the panel program promises, observed through its session.
use worth_query_host::facade::{
    application_contribution::WorthQueryProducerReadiness,
    application_entry::WorthQueryApplicationOutputDemandProgress as Progress,
    WorthQueryHostSession,
};

use super::panel::{Inspect, Resize};
use super::producer::{FirstCutProducer, RecutProducer, SheetDemand};
use super::program::{PanelProgram, SheetFeature, SheetGraph, PANEL_IDS, WIDTH};
use super::schema::*;
use super::Workshop;

type Session<'home> = WorthQueryHostSession<'home, PanelSchema, PanelProgram>;
type Ready<Producer> = WorthQueryProducerReadiness<SheetFeature, Producer>;

pub(super) const PANEL: u64 = PANEL_IDS[0];

/// Settles the panel's sheet and reports how many producer runs that took.
pub(super) fn cut(workshop: &Workshop) -> usize {
    cut_in(workshop, &workshop.session())
}

pub(super) fn cut_in(workshop: &Workshop, session: &Session<'_>) -> usize {
    let mut demand = session
        .request(&session.fresh_scope())
        .demand(SheetDemand(PANEL))
        .start_in_program::<PanelProgram, SheetGraph>(workshop.home.runtime())
        .expect("the sheet demand is admitted")
        .into_continuation();
    let contacts = (0..16)
        .find_map(
            |_| match session.compute().advance_demand(&mut demand).unwrap() {
                Progress::Settled(settled) => Some(settled.producer_contacts_in_this_demand()),
                Progress::Progressed | Progress::Pending => None,
            },
        )
        .expect("the sheet demand settles");
    demand.close();
    contacts
}

pub(super) fn sheet(workshop: &Workshop) -> Option<SheetView> {
    let mut rows = workshop
        .session()
        .query(ReadSheet { panel: PANEL })
        .expect("the owner reads the sheet");
    assert!(rows.len() <= 1);
    rows.pop()
}

#[test]
fn the_required_pair_creates_a_sheet_and_then_settles_that_same_sheet() {
    let workshop = Workshop::open();
    let expected = |area, settled_drafts| {
        Some(SheetView {
            panel: PANEL,
            area,
            settled_drafts,
        })
    };
    assert_eq!(sheet(&workshop), None);

    assert_eq!(cut(&workshop), 1);
    assert_eq!(sheet(&workshop), expected(WIDTH * WIDTH, 0));

    // The first recut settles the draft; the second finds none left.
    for width in [5, 6] {
        workshop
            .session()
            .run(Resize {
                panel: PANEL,
                width,
            })
            .expect("the owner resizes the panel");
        assert_eq!(cut(&workshop), 1);
        assert_eq!(sheet(&workshop), expected(width * width, 1));
    }
}

#[test]
fn the_same_authored_panel_can_have_different_outputs_after_a_recut() {
    let existing = Workshop::open();
    let fresh = Workshop::open();
    assert_eq!(cut(&existing), 1);
    assert_eq!(sheet(&fresh), None);

    let panel = PANEL;
    let width = 5;
    for workshop in [&existing, &fresh] {
        workshop.session().run(Resize { panel, width }).unwrap();
        assert_eq!(
            workshop.session().query(ReadPanel { panel }).unwrap(),
            [PanelView { id: panel, width }],
        );
        assert_eq!(cut(workshop), 1);
    }

    assert_eq!(
        sheet(&existing),
        Some(SheetView {
            panel,
            area: width * width,
            settled_drafts: 1,
        }),
    );
    assert_eq!(
        sheet(&fresh),
        Some(SheetView {
            panel,
            area: width * width,
            settled_drafts: 0,
        }),
    );
}

#[test]
fn a_cut_evaluates_its_producer_and_that_producers_readiness_once() {
    let workshop = Workshop::open();
    let counted = workshop.session().with_work_ledger();
    let mut cut_of = |session: &Session<'_>| cut_in(&workshop, session);
    for width in [None, Some(5), Some(6)] {
        if let Some(width) = width {
            let panel = PANEL;
            workshop.session().run(Resize { panel, width }).unwrap();
        }
        let (_, ledger) = counted.record(&mut cut_of);
        let first = u64::from(width.is_none());
        let evals = [
            ledger.producer_evals::<FirstCutProducer>(),
            ledger.signal_node_evals::<Ready<FirstCutProducer>>(),
            ledger.producer_evals::<RecutProducer>(),
            ledger.signal_node_evals::<Ready<RecutProducer>>(),
        ];
        assert_eq!(evals, [first, first, 1 - first, 1 - first]);
    }
}

#[test]
fn a_query_walks_a_derived_relation_from_its_scope() {
    let rows = Workshop::open()
        .session()
        .query(ReadNeighbours { panel: PANEL })
        .expect("the owner reads the neighbours");
    let ids: Vec<_> = rows.iter().map(|panel| panel.id).collect();
    assert_eq!(ids, PANEL_IDS[1..], "the panel's own edge is left out");
}

#[test]
fn a_derived_relation_reaches_the_projected_sides_of_its_entity() {
    let workshop = Workshop::open();
    let mut sides = workshop
        .session()
        .run(Inspect { panel: PANEL })
        .expect("the owner inspects the panel")
        .into_result();
    sides.sort();
    assert_eq!(sides, ["Back", "Front"]);
}

#[test]
fn a_cancelled_session_output_demand_keeps_its_report_on_both_media() {
    use worth_query_host::facade::{
        admission::authenticated_principal::WorthQueryCancellationSource,
        application_entry::{
            WorthQueryApplicationOutputDemandDenial, WorthQueryOutputDemandControls,
        },
        DiagnosticDetail, ReportProjection, WorthQueryRefusalCategory, WorthQueryUserFacingRefusal,
    };

    let directory = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("cancelled-sheet-demand-{}", std::process::id()));
    for path in [None, Some(directory.as_path())] {
        let workshop = Workshop::open_in(path);
        let cancellation = WorthQueryCancellationSource::new();
        let session = workshop.session().with_cancellation(cancellation.token());
        cancellation.cancel();
        let Err(refusal @ WorthQueryApplicationOutputDemandDenial::Demand(_)) =
            session.compute().demand(
                SheetDemand(PANEL),
                WorthQueryOutputDemandControls::default(),
            )
        else {
            panic!("the cancelled session must refuse to start the demand");
        };
        let summary = refusal.user_summary();
        assert_eq!(summary.category(), WorthQueryRefusalCategory::Interrupted);
        assert_eq!(summary.code(), Some("query.request.output_demand"));
        assert_eq!(summary.retry_hint(), None);
        assert_eq!(
            summary.operator_report(),
            Some(&refusal.to_operator_report(DiagnosticDetail::Redacted))
        );
    }
    std::fs::remove_dir_all(directory).unwrap();
}

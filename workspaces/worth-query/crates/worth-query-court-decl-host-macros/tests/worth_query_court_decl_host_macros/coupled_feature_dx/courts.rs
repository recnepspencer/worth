//! What the panel program promises, observed through its session.
use worth_query_host::facade::application_entry::WorthQueryApplicationOutputDemandProgress as Progress;

use super::panel::{Inspect, Resize};
use super::producer::SheetDemand;
use super::program::{PanelProgram, SheetGraph, PANEL_IDS, WIDTH};
use super::schema::*;
use super::Workshop;

const PANEL: u64 = PANEL_IDS[0];

/// Settles the panel's sheet and reports how many producer runs that took.
fn cut(workshop: &Workshop) -> usize {
    let session = workshop.session();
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

fn sheet(workshop: &Workshop) -> Option<SheetView> {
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

use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;
use worth_query_ops::PinnedSnapshotOpsExt;

mod earlier;
mod standing;

#[derive(WorthEntity)]
#[worth(name="formula.piece",disclosed_with=Track, via=track, local_key=Ordinal)]
pub struct Piece {
    pub track: EntityRef<Track>,
    pub start: i64,
    #[worth(derived = "start + 2")]
    pub end: i64,
}
#[derive(WorthManagedIndex)]
#[worth(name="formula.windows",on=Piece,ordered(end))]
pub struct Ends;
#[derive(WorthProducer)]
#[worth(name="formula.place", subject = Booking, output=u64, emits(Piece), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::START))]
pub struct Place;
worth_program! {
    pub struct Layout;
    name:"formula.layout",
    entities:[Booking,Track,Piece],
    indexes:[Ends],
    producers:[Place],
    actions:[Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn layout() -> (Home<Layout>, Session<Layout>, EntityRef<Booking>) {
    let home = worth_query_open::HomeBuilder::<Layout>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(ExecutionRequestPolicy::Automatic(8.try_into().unwrap())),
    )
    .bind_footprint(Booking::POSITION, 1, |r| Footprint::Keys(vec![r]))
    .bind_row_producer::<Place>(|r, id, rows| {
        rows.put(
            Ordinal(0),
            NewPiece {
                start: r.read_field(id, Booking::START)?,
            },
        )?;
        Ok(1)
    })
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (last, receipt) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(booking(track, 1, 3, 10, 0.1))?;
            d.insert(booking(track, 2, 8, 10, 0.5))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(receipt.derived().dag_nodes_executed, 2);
    (home, s, last)
}

#[test]
fn an_emitted_rows_index_tracks_its_computed_upper_bound() {
    let (_home, s, _) = layout();
    assert_eq!(
        s.pin()
            .unwrap()
            .probe::<Ends>(&IndexProbe::succ([Value::Int(4)]))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn causal_computed_end_depends_on_emitted_start_at_the_next_depth() {
    let (_home, s, last) = layout();
    let pin = s.pin().unwrap();
    let piece = pin
        .probe::<Ends>(&IndexProbe::succ([Value::Int(7)]))
        .unwrap()[0]
        .id()
        .unwrap();
    let budget = worth_query_ops::CausalBudget {
        max_depth: 2,
        max_nodes: 32,
    };
    let tree = pin.why_derived(piece, Piece::END, budget).unwrap().unwrap();
    assert!(
        tree.edges
            .contains(&(tree.root, (piece.id(), Piece::START.id()))),
        "{tree:?}"
    );
    let shallow = pin
        .impact(
            last,
            Booking::START,
            worth_query_ops::CausalBudget {
                max_depth: 1,
                ..budget
            },
        )
        .unwrap();
    assert!(shallow.derived.contains(&(piece.id(), Piece::START.id())));
    assert!(!shallow.derived.contains(&(piece.id(), Piece::END.id())));
    assert!(pin
        .impact(last, Booking::START, budget)
        .unwrap()
        .derived
        .contains(&(piece.id(), Piece::END.id())));
}

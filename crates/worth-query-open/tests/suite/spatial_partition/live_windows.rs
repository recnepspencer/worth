//! Floor and viewport form one selector, even when floor is declared first.
use super::super::fixture::{Held, Seen, SCOPE};
use super::{cube, edit, open, principal, Calls, Map, MapOp, Room, EDITOR, VIEWER};
use worth_query_decl::{SpatialBox, WorthQuery};
use worth_query_host::{GrantTarget, Pace, Session, SnapshotRead};
use worth_query_open::RamDisk;
use worth_query_ops::OpsQueryPageExt;
use worth_query_ops::QueryPlan;

#[derive(WorthQuery)]
#[worth(name = "map.rooms_in_view", from = Room, public)]
pub struct RoomsInView {
    #[worth(on = Room::FLOOR, cmp = Eq)]
    pub floor: u64,
    #[worth(on = Room::AREA, overlaps, within = Room::FLOOR)]
    pub window: SpatialBox<3>,
}

fn watch(reader: &Session<Map>, floor: u64, low: f64) -> Held<Map, RoomsInView> {
    let query = RoomsInView {
        floor,
        window: cube(low),
    };
    Held::new(reader.live(query, Pace::immediate()).unwrap())
}

#[test]
fn moving_inside_one_window_judges_only_that_viewer_on_a_shared_floor() {
    let home = open(&RamDisk::new(), Calls::default());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let room = edit(
        &editor,
        vec![
            MapOp::InsertBuilding { address: 11 },
            MapOp::InsertRoomOnLastBuilding {
                floor: 2,
                area: cube(0.),
            },
        ],
    )
    .rooms[0];
    let readers: Vec<_> = (0..100)
        .map(|i| {
            home.session(principal(&home, &format!("viewer{i}"), VIEWER))
                .unwrap()
        })
        .collect();
    let mut pages: Vec<_> = readers
        .iter()
        .enumerate()
        .map(|(i, reader)| {
            let mut page = watch(reader, 2, i as f64 * 32.);
            assert_eq!(page.poll(), Seen::Rows(usize::from(i == 0)));
            page
        })
        .collect();
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .live_dispatch();
    edit(
        &editor,
        vec![MapOp::SetRoomArea {
            room,
            area: cube(1.),
        }],
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .live_dispatch()
            .judged
            - before.judged,
        1
    );
    assert_eq!(pages[0].poll(), Seen::Rows(1));
    for page in pages.iter_mut().skip(1) {
        assert_eq!(page.poll(), Seen::Quiet);
    }
}

#[test]
fn floor_windows_follow_revocation_and_keep_fork_edits_separate_after_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk, Calls::default());
    let author = principal(&home, "editor", EDITOR);
    let first = principal(&home, "first", VIEWER);
    let second = principal(&home, "second", VIEWER);
    let editor = home.session(author).unwrap();
    let room = edit(
        &editor,
        vec![
            MapOp::InsertBuilding { address: 11 },
            MapOp::InsertRoomOnLastBuilding {
                floor: 1,
                area: cube(0.),
            },
        ],
    )
    .rooms[0];
    let fork = editor.branches().create("upstairs").unwrap();
    {
        let a = home.session(first).unwrap();
        let b = home.session(second).unwrap();
        let mut one = watch(&a, 1, 0.);
        let mut two = watch(&b, 2, 0.);
        assert_eq!((one.poll(), two.poll()), (Seen::Rows(1), Seen::Rows(0)));
        editor.branches().switch(fork).unwrap();
        edit(&editor, vec![MapOp::SetRoomFloor { room, floor: 2 }]);
        assert_eq!((one.poll(), two.poll()), (Seen::Quiet, Seen::Quiet));
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"first"),
            )
        })
        .unwrap();
        assert_eq!(one.poll(), Seen::Rows(0));
    }
    drop(editor);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk, Calls::default());
    let editor = home.session(author).unwrap();
    let mut main = watch(&home.session(second).unwrap(), 2, 0.);
    assert_eq!(main.poll(), Seen::Rows(0));
    editor.branches().switch(fork).unwrap();
    let rows = editor
        .pin()
        .unwrap()
        .query(RoomsInView {
            floor: 2,
            window: cube(0.),
        })
        .unwrap();
    assert_eq!(rows.plan(), QueryPlan::Spatial { index: "map.rooms" });
    let mut upstairs = watch(&editor, 2, 0.);
    assert_eq!(upstairs.poll(), Seen::Rows(1));
    edit(
        &editor,
        vec![MapOp::SetRoomArea {
            room,
            area: cube(30.),
        }],
    );
    assert_eq!(upstairs.poll(), Seen::Rows(0));
    assert_eq!(main.poll(), Seen::Quiet);
    assert_eq!(
        watch(&home.session(first).unwrap(), 1, 0.).poll(),
        Seen::Rows(0)
    );
}

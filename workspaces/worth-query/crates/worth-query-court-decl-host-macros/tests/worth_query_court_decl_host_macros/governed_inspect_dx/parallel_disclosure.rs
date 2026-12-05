use std::sync::{Arc, Barrier};

use super::*;

#[test]
fn concurrent_pinned_inspection_reveals_only_the_principals_reached_rows() {
    let quiet_directory = crate::test_directory::TestDirectory::new("pinned-disclosure-quiet");
    let busy_directory = crate::test_directory::TestDirectory::new("pinned-disclosure-busy");
    for [quiet, busy] in [
        [None, None],
        [
            Some(quiet_directory.path().to_owned()),
            Some(busy_directory.path().to_owned()),
        ],
    ] {
        let worlds = [
            Arc::new(Board::open_at(quiet, 0)),
            Arc::new(Board::open_at(busy, 50)),
        ];
        let start = &Barrier::new(8);
        let results = std::thread::scope(|threads| {
            let mut reads = Vec::new();
            for (world, board) in worlds.iter().enumerate() {
                for (principal, kind) in [
                    ("contractor", "Task"),
                    ("contractor", "Sprint"),
                    ("owner", "Task"),
                    ("owner", "Sprint"),
                ] {
                    let board = Arc::clone(board);
                    reads.push(threads.spawn(move || {
                        start.wait();
                        let session = board.session_of(principal);
                        let snapshot = session.pin_snapshot().unwrap();
                        let inspect = snapshot.inspect();
                        let mut pages = Vec::new();
                        let mut after = None;
                        loop {
                            let page = inspect.entities(kind, after.as_ref(), limit(2));
                            after = page.as_ref().ok().and_then(|page| page.next_cursor.clone());
                            pages.push(page);
                            if after.is_none() {
                                break;
                            }
                        }
                        (world, principal, kind, pages)
                    }));
                }
            }
            reads
                .into_iter()
                .map(|read| read.join().unwrap())
                .collect::<Vec<_>>()
        });
        let pages = |world, principal, kind| {
            &results
                .iter()
                .find(|entry| (entry.0, entry.1, entry.2) == (world, principal, kind))
                .unwrap()
                .3
        };
        let tasks = pages(0, "contractor", "Task");
        assert_eq!(tasks, pages(1, "contractor", "Task"));
        assert_eq!(keys(tasks), ["BUG-1", "BUG-2", "OPS-1", "OPS-2", "UX-1"]);
        let sprints = pages(0, "contractor", "Sprint");
        assert_eq!(sprints, pages(1, "contractor", "Sprint"));
        assert_eq!(keys(sprints), [PUBLIC_SPRINT]);

        let quiet_owner = keys(pages(0, "owner", "Task"));
        let busy_owner = keys(pages(1, "owner", "Task"));
        assert_eq!(quiet_owner.len(), 5);
        assert_eq!(busy_owner.len(), 55);
        assert!(secret_tasks(50).all(|key| busy_owner.contains(&key)));
        assert_eq!(
            keys(pages(1, "owner", "Sprint")),
            [SECRET_SPRINT, PUBLIC_SPRINT]
        );
    }
}

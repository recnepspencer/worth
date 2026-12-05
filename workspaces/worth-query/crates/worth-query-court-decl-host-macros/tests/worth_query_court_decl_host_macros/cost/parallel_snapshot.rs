use std::hint::black_box;
use std::sync::Barrier;
use std::time::Instant;

use crate::session_reading::{
    program::{self, BodyProgram, AREA, BODY_IDS, OWNERS},
    readings::{OrbitOrder, Probe},
    schema::{Body, BodyRow, NextBody},
};
use std::sync::Arc;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntitySeed, WorthQueryApplicationRelationSeed,
};
use worth_query_host::{
    facade::admission::authenticated_principal::WorthQueryAdmissionClock, Home,
};

const LARGE_ORBIT: std::ops::Range<u64> = 1_000..1_256;

#[test]
#[ignore = "reports release throughput on an idle machine"]
fn shared_pinned_snapshot_read_throughput_at_one_and_eight_threads() {
    let directory = crate::test_directory::TestDirectory::new("parallel-snapshot-cost");
    for (medium, path) in [("Memory", None), ("Directory", Some(directory.path()))] {
        let clock = WorthQueryAdmissionClock::system();
        let config = program::config(&clock, &Probe::default(), false)
            .with_initial_state_rows(1_024)
            .with_initial_state(|_, graph, installed| {
                program::seed(graph, installed)?;
                for member in LARGE_ORBIT {
                    graph.bind_entity(
                        WorthQueryApplicationEntitySeed::new(
                            Body::reference(),
                            program::body_key(member),
                        )
                        .field(BodyRow::COL.id, member)
                        .field(BodyRow::COL.size, AREA),
                    )?;
                }
                for member in LARGE_ORBIT {
                    let successor = if member + 1 == LARGE_ORBIT.end {
                        LARGE_ORBIT.start
                    } else {
                        member + 1
                    };
                    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                        NextBody::reference(),
                        format!("orbit-{member}"),
                        program::body_key(member),
                        program::body_key(successor),
                    ))?;
                }
                Ok(())
            });
        let home = Arc::new(match path {
            Some(path) => Home::<BodyProgram>::open_directory(path, config).unwrap(),
            None => Home::<BodyProgram>::open_memory(config).unwrap(),
        });
        let session = home
            .local_session(program::local(OWNERS[0]), &clock)
            .unwrap();
        let snapshot = session.pin_snapshot().unwrap();
        for (root, members, reads) in [(BODY_IDS[0], 2, 8_192), (LARGE_ORBIT.start, 256, 1_024)] {
            let read = || snapshot.read::<OrbitOrder>(&root, &()).unwrap();
            for _ in 0..32 {
                assert_eq!(read().len(), members);
            }
            for trial in 1..=3 {
                let single = throughput(1, reads, members, &read);
                let concurrent = throughput(8, reads, members, &read);
                println!(
                    "{medium}, {members} orbit members, trial {trial}, reads/s: 1 thread {single:.2}, 8 threads {concurrent:.2}, {:.2}x",
                    concurrent / single,
                );
            }
        }
    }
}

fn throughput(
    width: usize,
    reads: usize,
    members: usize,
    read: &(impl Fn() -> Arc<Vec<u64>> + Sync),
) -> f64 {
    let start = &Barrier::new(width + 1);
    std::thread::scope(|threads| {
        let readers = (0..width)
            .map(|_| {
                threads.spawn(move || {
                    start.wait();
                    for _ in 0..reads / width {
                        let value = read();
                        assert_eq!(black_box(value.len()), members);
                    }
                })
            })
            .collect::<Vec<_>>();
        let began = Instant::now();
        start.wait();
        for reader in readers {
            reader.join().unwrap();
        }
        reads as f64 / began.elapsed().as_secs_f64()
    })
}

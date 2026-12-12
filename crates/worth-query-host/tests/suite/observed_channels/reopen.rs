use super::*;
use crate::suite::directory_open::{image, in_directory};
use worth_query_host::DirectoryMode::{CreateOnly, ExistingOnly};

#[test]
fn reporter_ownership_is_local_to_each_read_only_process() {
    const CHILD: &str = "WORTH_REOPEN_REPORTER_HOME";
    if let Some(path) = std::env::var_os(CHILD) {
        let (home, report) = Home::<Cell>::directory(
            std::path::Path::new(&path),
            ExistingOnly,
            config(HOME, &clock()),
        )
        .open()
        .unwrap();
        assert!(!report.writer_active);
        let who = home.governance().find_principal(b"worker").unwrap().0;
        let worker = home.session(who).unwrap();
        let connect = || {
            worker
                .enroll_reporter::<Health>(Timestamp::from_unix_micros(i64::MAX))
                .unwrap()
        };
        let first = connect();
        assert_eq!(
            first.report(1, health(1).encode_report().unwrap()).unwrap(),
            ReportStatus::Accepted
        );
        let replacement = connect();
        assert!(!first.is_current().unwrap());
        assert!(first.report(2, health(2).encode_report().unwrap()).is_err());
        drop(first);
        assert!(replacement.is_current().unwrap());
        drop(replacement);
        drop(worker);
        home.close().unwrap();
        let m = home.media_counters();
        assert_eq!((m.write_bytes, m.syncs(), m.atomic_replaces), (0, 0, 0));
        return;
    }
    in_directory("reporters", |path| {
        let home = Home::<Cell>::directory(path, CreateOnly, config(HOME, &clock()))
            .open()
            .unwrap()
            .0;
        entrant(&home, "worker");
        home.close().unwrap();
        drop(home);
        let before = image(path);
        for _ in 0..2 {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .arg(std::thread::current().name().unwrap())
                .arg("--exact")
                .env(CHILD, path)
                .output()
                .unwrap();
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
                "{output:?}"
            );
            assert_eq!(image(path), before);
        }
    });
}

#[test]
fn epoch_activation_preserves_the_current_reporter() {
    let World {
        disk,
        clock,
        home,
        planner,
        worker,
        row,
        ..
    } = World::new();
    let (p, w) = (planner.principal(), worker.principal());
    drop((planner, worker));
    home.close().unwrap();
    drop(home);
    let (home, report) = Home::<Cell>::open(RamMedia::new(&disk), config(HOME, &clock)).unwrap();
    assert!(!report.writer_active);
    let worker = home.session(w).unwrap();
    let conn = worker
        .enroll_reporter::<Health>(Timestamp::from_unix_micros(i64::MAX))
        .unwrap();
    assert!(conn.is_current().unwrap());
    let planner = home.session(p).unwrap();
    planner
        .act::<Assign, _>(Run::Fresh, row.id(), None, |d| {
            d.set(row, Worker::ALLOCATED, 2)
        })
        .unwrap();
    assert!(conn.is_current().unwrap());
    assert_eq!(
        conn.report(1, health(2).encode_report().unwrap()).unwrap(),
        ReportStatus::Accepted
    );
}

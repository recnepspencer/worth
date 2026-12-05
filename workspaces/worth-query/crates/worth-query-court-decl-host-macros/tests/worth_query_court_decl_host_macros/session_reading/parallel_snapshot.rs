use std::sync::{mpsc, Arc, Barrier, Condvar, Mutex};

use worth_query_host::{
    facade::admission::authenticated_principal::WorthQueryAdmissionClock, Home,
};

use super::program::{self, AREA, BODY_IDS, OWNERS};
use super::readings::{Display, Probe};
use super::{BodyProgram, PROMPTLY};

const READERS: usize = 8;

#[test]
fn eight_readers_share_one_pinned_basis_and_overlap_in_observation() {
    let directory = crate::test_directory::TestDirectory::new("parallel-snapshot");
    for path in [None, Some(directory.path())] {
        let (entered, observed) = mpsc::channel();
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let probe = Probe::observing({
            let release = Arc::clone(&release);
            move || {
                entered.send(()).unwrap();
                let (released, ready) = &*release;
                drop(
                    ready
                        .wait_while(released.lock().unwrap(), |released| !*released)
                        .unwrap(),
                );
            }
        });
        let clock = WorthQueryAdmissionClock::system();
        let config = program::config(&clock, &probe, false);
        let home = Arc::new(match path {
            Some(path) => Home::<BodyProgram>::open_directory(path, config).unwrap(),
            None => Home::<BodyProgram>::open_memory(config).unwrap(),
        });
        let session = home
            .local_session(program::local(OWNERS[0]), &clock)
            .unwrap();
        let snapshot = &session.pin_snapshot().unwrap();
        let start = &Barrier::new(READERS + 1);
        std::thread::scope(|threads| {
            let readers = (0..READERS)
                .map(|reader| {
                    let home = Arc::clone(&home);
                    threads.spawn(move || {
                        start.wait();
                        let answer = snapshot.read::<Display>(&BODY_IDS[0], &(reader as u64));
                        drop(home);
                        answer
                    })
                })
                .collect::<Vec<_>>();
            start.wait();
            let reached = (0..READERS).try_for_each(|_| observed.recv_timeout(PROMPTLY));
            *release.0.lock().unwrap() = true;
            release.1.notify_all();
            reached.expect("every reader reaches native observation while its peers are paused");
            for reader in readers {
                assert_eq!(*reader.join().unwrap().unwrap(), AREA * 2);
            }
        });
    }
}

#[test]
fn an_owned_snapshot_keeps_home_close_from_reclaiming_its_basis() {
    use worth_query_host::facade::WorthQueryHomeCloseOptions;

    let directory = crate::test_directory::TestDirectory::new("snapshot-close");
    for path in [None, Some(directory.path())] {
        let clock = WorthQueryAdmissionClock::system();
        let open = || {
            let config = program::config(&clock, &Probe::default(), false);
            match path {
                Some(path) => Home::<BodyProgram>::open_directory(path, config).unwrap(),
                None => Home::<BodyProgram>::open_memory(config).unwrap(),
            }
        };
        let home = open();
        let snapshot = home
            .local_session(program::local(OWNERS[0]), &clock)
            .unwrap()
            .into_owned()
            .pin_snapshot()
            .unwrap();
        let refusal = home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .err()
            .expect("a held snapshot prevents close");
        let home = refusal
            .resume()
            .expect("refusal preserves the serving Home");
        assert_eq!(
            *snapshot.read::<Display>(&BODY_IDS[0], &0).unwrap(),
            AREA * 2
        );
        drop(snapshot);
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();

        if path.is_some() {
            let reopened = open();
            reopened
                .close_with(WorthQueryHomeCloseOptions::DEFAULT)
                .unwrap()
                .reclaim();
        }
    }
}

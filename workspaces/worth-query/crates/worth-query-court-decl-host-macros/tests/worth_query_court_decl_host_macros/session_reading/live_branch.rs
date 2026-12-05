//! Installed branch readings re-admit the principal on meaningful delivery.
use std::time::Duration;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    branches::{BranchName, BranchReadingDelivery},
    primary_graph::ObservationPolicy,
    WorthQueryHomeCloseOptions,
};

use super::program::{self, AREA, BODY_IDS, OUTSIDER, OWNERS};
use super::readings::{Governed, Probe};
use super::schema::{Edit, Verb};

#[test]
fn branch_reading_watches_follow_the_named_occurrence_in_both_media() {
    let directory = crate::test_directory::TestDirectory::new("live-branch-reading");
    let clock = WorthQueryAdmissionClock::system();
    let probe = Probe::default();
    let body = BODY_IDS[0];
    for path in [None, Some(directory.path())] {
        let home = program::open_on(path, &clock, &probe, false).unwrap();
        let session = home
            .local_session(program::local(OWNERS[0]), &clock)
            .unwrap();
        let branches = session.branches();
        let main = session.branch();
        let name = BranchName::new("reading-experiment").unwrap();
        let revision = branches.observe(main).unwrap().revision();
        let experiment = branches
            .create_branch(main, &name, revision)
            .unwrap()
            .branch();
        let graph = branches.live_graph(&experiment).unwrap();
        let mut watch = graph
            .observe(ObservationPolicy::meaningful_change())
            .subscribe_reading::<Governed>(&body)
            .unwrap();
        assert_eq!(*watch.current().unwrap(), AREA);
        let outsider = home
            .local_session(program::local(OUTSIDER), &clock)
            .unwrap();
        assert!(outsider.branches().live_graph(&experiment).is_err());

        session
            .run(Edit {
                body,
                verb: Verb::Resize(31),
            })
            .unwrap();
        assert!(watch.next(Duration::ZERO).unwrap().is_none());
        session
            .clone()
            .on_branch(experiment)
            .run(Edit {
                body,
                verb: Verb::Resize(47),
            })
            .unwrap();
        assert!(matches!(
            watch.next(super::PROMPTLY).unwrap(),
            Some(BranchReadingDelivery::Value(value)) if *value == 47
        ));
        branches.delete_branch(&name).unwrap();
        assert!(matches!(
            watch.next(Duration::ZERO).unwrap(),
            Some(BranchReadingDelivery::BranchClosed)
        ));
        assert!(watch.next(Duration::ZERO).unwrap().is_none());

        let mut main_watch = branches
            .live_graph(&main)
            .unwrap()
            .observe(ObservationPolicy::meaningful_change())
            .subscribe_reading::<Governed>(&body)
            .unwrap();
        drop((graph, outsider, session));
        assert!(home.close_with(WorthQueryHomeCloseOptions::DEFAULT).is_ok());
        assert!(matches!(
            main_watch.next(Duration::ZERO).unwrap(),
            Some(BranchReadingDelivery::BranchClosed)
        ));
    }
}

#[test]
fn branch_reading_reopens_from_the_directory_branch_head() {
    let directory = crate::test_directory::TestDirectory::new("cold-branch-reading");
    let clock = WorthQueryAdmissionClock::system();
    let probe = Probe::default();
    let body = BODY_IDS[0];
    let name = BranchName::new("reading-experiment").unwrap();
    let reading_from = |path| {
        let home = program::open_on(path, &clock, &probe, false).unwrap();
        let session = home
            .local_session(program::local(OWNERS[0]), &clock)
            .unwrap();
        let branches = session.branches();
        let main = session.branch();
        let revision = branches.observe(main).unwrap().revision();
        let experiment = branches
            .create_branch(main, &name, revision)
            .unwrap()
            .branch();
        session
            .clone()
            .on_branch(experiment)
            .run(Edit {
                body,
                verb: Verb::Resize(46),
            })
            .unwrap();
        let watch = branches
            .live_graph(&experiment)
            .unwrap()
            .observe(ObservationPolicy::meaningful_change())
            .subscribe_reading::<Governed>(&body)
            .unwrap();
        let value = watch.current().unwrap().to_le_bytes();
        drop(session);
        assert!(home.close_with(WorthQueryHomeCloseOptions::DEFAULT).is_ok());
        value
    };
    let memory = reading_from(None);
    assert_eq!(reading_from(Some(directory.path())), memory);

    let home = program::open_on(Some(directory.path()), &clock, &probe, false).unwrap();
    let session = home
        .local_session(program::local(OWNERS[0]), &clock)
        .unwrap();
    let branches = session.branches();
    let experiment = branches.branch(&name).unwrap().unwrap().branch();
    let watch = branches
        .live_graph(&experiment)
        .unwrap()
        .observe(ObservationPolicy::meaningful_change())
        .subscribe_reading::<Governed>(&body)
        .unwrap();
    assert_eq!(watch.current().unwrap().to_le_bytes(), memory);
    assert_eq!(*session.read::<Governed>(&body, &()).unwrap(), AREA);
    branches.delete_branch(&name).unwrap();
}

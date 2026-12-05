//! Readings authorize independently and observe one snapshot across a commit.
use worth_query_execution::facade::primary_graph::WorthQuerySessionReadingDenial;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock, WorthQueryReadDenial,
    WorthQuerySessionReadBasis, WorthQuerySessionSnapshot,
};

use super::program::{self, AREA, BODY_IDS, OUTSIDER, OWNERS};
use super::readings::{Display, Governed, Probe};
use super::schema::{Edit, Verb};
use super::{BodyProgram, BodySchema};

fn governed_value(basis: &impl WorthQuerySessionReadBasis<BodySchema>, body: u64) -> u64 {
    *basis.read::<Governed>(&body, &()).unwrap()
}

#[test]
fn snapshot_readings_share_the_pinned_commit_on_borrowed_and_owned_sessions() {
    let directory = crate::test_directory::TestDirectory::new("reading-snapshot");
    for path in [None, Some(directory.path())] {
        let clock = WorthQueryAdmissionClock::system();
        let probe = Probe::default();
        let home = program::open_on(path, &clock, &probe, false).unwrap();
        let reader = home
            .local_session(program::local(OWNERS[0]), &clock)
            .unwrap();
        let writer = home
            .local_session(program::local(OWNERS[1]), &clock)
            .unwrap();
        let body = BODY_IDS[0];
        let compose = |snapshot: &WorthQuerySessionSnapshot<'_, '_, BodySchema, BodyProgram>,
                       before,
                       after| {
            let commit = snapshot.selected_commit().clone();
            assert_eq!(*snapshot.read::<Display>(&body, &1).unwrap(), before + AREA);
            writer
                .run(Edit {
                    body,
                    verb: Verb::Resize(after),
                })
                .unwrap();
            assert_ne!(writer.pin_snapshot().unwrap().selected_commit(), &commit);
            // Make the newer value a live memo hit candidate before reading the pin.
            assert_eq!(governed_value(&reader, body), after);
            assert_eq!(governed_value(snapshot, body), before);
            assert_eq!(*snapshot.read::<Display>(&body, &1).unwrap(), before + AREA);
            assert_eq!(*reader.read::<Governed>(&body, &()).unwrap(), after);
        };
        let expected = reader
            .pin_snapshot()
            .unwrap()
            .head_token()
            .unwrap()
            .unwrap();
        let pinned = reader.pin_snapshot_at_head(expected).unwrap();
        reader
            .snapshot_at_head(expected, |snapshot| compose(snapshot, AREA, 31))
            .unwrap();
        assert_eq!(*pinned.read::<Governed>(&body, &()).unwrap(), AREA);
        let expected = reader
            .pin_snapshot()
            .unwrap()
            .head_token()
            .unwrap()
            .unwrap();
        let owned = reader.clone().into_owned();
        let pinned = owned.pin_snapshot_at_head(expected).unwrap();
        owned
            .snapshot_at_head(expected, |snapshot| compose(snapshot, 31, 47))
            .unwrap();
        assert_eq!(*pinned.read::<Governed>(&body, &()).unwrap(), 31);

        let outsider = home
            .local_session(program::local(OUTSIDER), &clock)
            .unwrap();
        let deny = |snapshot: &WorthQuerySessionSnapshot<'_, '_, BodySchema, BodyProgram>| {
            assert_eq!(*snapshot.read::<Display>(&body, &1).unwrap(), 47 + AREA);
            assert!(matches!(
                snapshot.read::<Governed>(&body, &()),
                Err(WorthQueryReadDenial::Reading(
                    WorthQuerySessionReadingDenial::Authorization(_)
                ))
            ));
        };
        outsider.snapshot(deny).unwrap();
        outsider.into_owned().snapshot(deny).unwrap();
    }
}

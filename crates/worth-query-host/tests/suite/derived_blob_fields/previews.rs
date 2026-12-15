//! A preview settles and reads an emitted blob exactly as its commit
//! would, and neither a preview nor a refused commit stores any of it.

use super::*;
use crate::suite::fixture::OWNER;
use crate::suite::zero_write_previews::writes;
use worth_query_host::{Ability, ReclaimLimits, Resolutions, MAIN};

/// Runs `check` and asserts the home's media saw no write.
fn untouched<T>(home: &Home<Studio>, check: impl FnOnce() -> T) -> T {
    let counted = writes(home.media_counters());
    let answer = check();
    assert_eq!(writes(home.media_counters()), counted);
    answer
}

fn swept(home: &Home<Studio>) -> u64 {
    let report = home
        .storage()
        .reclaim_within_budget(ReclaimLimits::UNBOUNDED);
    report.unwrap().objects_removed
}

#[test]
fn a_previewed_render_reads_its_blobs_and_writes_nothing() {
    let (home, session) = start(&RamDisk::new());
    insert(&session, scene(1, 5000, 1)).unwrap();
    let seen = untouched(&home, || {
        let insert =
            |d: &mut worth_query_host::Draft<'_, Studio, Edit>| d.insert(scene(1, 5000, 2));
        session.preview_act::<Edit, _, _>(session.principal(), None, insert, |_, preview| {
            let rows = preview.query(Frames)?;
            let ids = rows
                .rows()
                .iter()
                .map(|r| r.id().unwrap())
                .collect::<Vec<_>>();
            let fresh = ids
                .into_iter()
                .find(|id| frames(&session.pin().unwrap()) != [*id])
                .unwrap();
            let bytes = read_out(preview.open_blob(fresh, Frame::IMAGE)?.unwrap());
            Ok((bytes, preview.produced::<Digest, _>(fresh)?))
        })
    })
    .unwrap();
    let expected = picture(2, 0, 5000);
    assert_eq!(seen.0, encode_column(&expected).unwrap().as_bytes());
    assert_eq!(seen.1, Some(digest(&expected)));
    assert_eq!(frames(&session.pin().unwrap()).len(), 1);
    assert_eq!(swept(&home), 0);
}

#[test]
fn a_commit_its_downstream_refuses_leaves_no_blob_behind() {
    let (home, session) = start(&RamDisk::new());
    insert(&session, scene(1, 5000, 1)).unwrap();
    let refused = untouched(&home, || insert(&session, scene(1, 5000, REFUSED)));
    assert!(
        matches!(refused, Err(Error::ProducerRefused { reason }) if reason.contains("refused seed"))
    );
    assert_eq!(frames(&session.pin().unwrap()).len(), 1);
    assert_eq!(swept(&home), 0);
}

#[test]
fn a_merge_preview_names_the_blobs_and_its_merge_lands_them() {
    let (home, _) = start(&RamDisk::new());
    let rights = [OWNER, &[Ability::Merge]].concat();
    let session = home.session(principal(&home, "merger", &rights)).unwrap();
    let base = insert(&session, scene(1, 5000, 1)).unwrap();
    let fork = session.branches().create("work").unwrap();
    session.branches().switch(fork).unwrap();
    act(&session, |d| d.set(base, Scene::SEED, 3)).unwrap();
    session.branches().switch(MAIN).unwrap();
    act(&session, |d| d.set(base, Scene::FRAMES, 2)).unwrap();
    let choices = Resolutions::new();
    untouched(&home, || {
        session.branches().preview_merge(fork, &choices).map(drop)
    })
    .unwrap();
    session
        .branches()
        .merge_branch(fork, &choices, None, None)
        .unwrap();
    let pin = session.pin().unwrap();
    let ids = frames(&pin);
    assert_eq!(ids.len(), 2);
    for (number, id) in (0..).zip(ids) {
        let expected = picture(3, number, 5000);
        assert_eq!(image(&pin, id), Some(expected.clone()));
        assert_eq!(
            pin.produced::<Digest, _>(id).unwrap(),
            Some(digest(&expected))
        );
    }
}

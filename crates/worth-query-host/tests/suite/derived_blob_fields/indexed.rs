//! An index extracting keys from an emitted blob reads the content the
//! settlement attached, before the commit stores it: in a commit, a
//! zero-write preview, a merge preview, its merge and after a reopen.

use super::*;
use crate::suite::fixture::OWNER;
use crate::suite::zero_write_previews::writes;
use std::cell::Cell;
use worth_query_host::{Ability, IndexProbe, Resolutions, MAIN};
use worth_value::Value;

/// The probe for frames whose image is `picture`.
fn shaded(picture: &Picture) -> IndexProbe {
    IndexProbe::Exact(Value::Int(shade(
        encode_column(picture).unwrap().as_bytes(),
    )))
}

fn posted(pin: &PinnedSnapshot<Studio>, picture: &Picture) -> Vec<EntityRef<Frame>> {
    let hits = pin.probe::<ByShade>(&shaded(picture)).unwrap();
    hits.iter().map(|hit| hit.id().unwrap()).collect()
}

#[test]
fn an_index_extracts_an_emitted_blob_in_commits_previews_merges_and_after_reopen() {
    let disk = RamDisk::new();
    let (home, _) = start(&disk);
    let rights = [OWNER, &[Ability::Merge]].concat();
    let session = home.session(principal(&home, "merger", &rights)).unwrap();
    let id = insert(&session, scene(1, 5000, 1)).unwrap();
    let [frame] = frames(&session.pin().unwrap())[..] else {
        panic!("one frame")
    };
    assert_eq!(
        posted(&session.pin().unwrap(), &picture(1, 0, 5000)),
        [frame]
    );

    let counted = writes(home.media_counters());
    let seen = session.preview_act::<Edit, _, _>(
        session.principal(),
        None,
        |d| d.set(id, Scene::SEED, 2),
        |_, preview| {
            let hits = preview.probe::<ByShade>(&shaded(&picture(2, 0, 5000)))?;
            hits.iter()
                .map(|hit| hit.id())
                .collect::<Result<Vec<_>, _>>()
        },
    );
    assert_eq!(seen.unwrap(), [frame]);
    assert_eq!(writes(home.media_counters()), counted);

    let fork = session.branches().create("work").unwrap();
    session.branches().switch(fork).unwrap();
    act(&session, |d| d.set(id, Scene::SEED, 3)).unwrap();
    session.branches().switch(MAIN).unwrap();
    act(&session, |d| d.set(id, Scene::FRAMES, 2)).unwrap();
    let choices = Resolutions::new();
    let counted = writes(home.media_counters());
    session.branches().preview_merge(fork, &choices).unwrap();
    assert_eq!(writes(home.media_counters()), counted);
    session
        .branches()
        .merge_branch(fork, &choices, None, None)
        .unwrap();
    let pin = session.pin().unwrap();
    let ids = frames(&pin);
    assert_eq!(ids.len(), 2);
    for (number, frame) in (0..).zip(&ids) {
        assert_eq!(posted(&pin, &picture(3, number, 5000)), [*frame]);
    }
    assert!(posted(&pin, &picture(1, 0, 5000)).is_empty());
    let who = session.principal();
    drop((pin, session, home));

    let home = open(RamMedia::new(&disk), config());
    let session = home.session(who).unwrap();
    assert_eq!(
        posted(&session.pin().unwrap(), &picture(3, 1, 5000)),
        [ids[1]]
    );
    act(&session, |d| d.set(id, Scene::SEED, 4)).unwrap();
    let pin = session.pin().unwrap();
    for (number, frame) in (0..).zip(&ids) {
        assert_eq!(posted(&pin, &picture(4, number, 5000)), [*frame]);
    }
}

#[test]
fn a_render_rebased_over_a_racing_commit_posts_the_blob_it_emitted() {
    let disk = RamDisk::new();
    let (home, session) = start(&disk);
    let racer = home.session(session.principal()).unwrap();
    let left = insert(&session, scene(1, 4000, 1)).unwrap();
    let right = insert(&session, scene(1, 4000, 5)).unwrap();
    let fired = Cell::new(false);
    let (_, committed) = act(&session, |d| {
        if !fired.replace(true) {
            act(&racer, |d| d.set(right, Scene::SEED, 6)).unwrap();
        }
        d.set(left, Scene::SEED, 2)
    })
    .unwrap();
    assert_eq!(committed.attempts(), 1, "rebased, not rerun");
    let pin = session.pin().unwrap();
    assert_eq!(posted(&pin, &picture(2, 0, 4000)).len(), 1);
    assert_eq!(posted(&pin, &picture(6, 0, 4000)).len(), 1);
    assert!(posted(&pin, &picture(1, 0, 4000)).is_empty());
}

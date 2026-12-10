//! The slice's lifecycle on one medium, each step asserted where it
//! happens: one feature edit settling in its own revision, a branch edit
//! merged back, a durable frontier pin, a revoked field, and a cold
//! reboot. It answers what readers observe after the reboot, which the
//! slice compares across media.

use cad_slice_court::{
    expected, keys_meeting, mesh_digests, reconcile, settle_edit, spatial_answers, survey, Body,
    Cast, Features, GeometryProducer, Observed, Slice,
};
use worth_query_host::{
    BlobRef, ChangeKind, DisclosedField, Error, Home, ReadAccess, Resolutions, Session, MAIN,
};

use super::gates::{meshes_match_oracle, producer_ran, unaffected_digests_kept};
use crate::{build, index, Medium, World};

/// The body whose feature the slice edits on main.
pub const EDITED: u32 = 42;
/// The body a branch edits before it merges back.
const BRANCHED: u32 = 7;
/// The body main edits while the branch is open.
const CONCURRENT: u32 = 13;
/// A shared body the reviewer reads.
const WATCHED: u32 = 3;
/// A restricted body the reviewer never sees.
const RESTRICTED_BODY: u32 = 9;

/// What readers observe after the cold reboot.
#[derive(Debug, PartialEq)]
pub struct Transcript {
    pub designer: Vec<Observed>,
    pub reviewer: Vec<Observed>,
    pub frontier: Vec<Observed>,
    pub pinned_before_revocation: Vec<Observed>,
    pub designer_spatial: Vec<Vec<u32>>,
    pub reviewer_spatial: Vec<Vec<u32>>,
    pub digests: Vec<Option<BlobRef>>,
}

/// Edits one feature of `key` from the world's features to `after`.
fn edit<P>(session: &Session<P>, world: &mut World, key: u32, after: Features) {
    let producer = GeometryProducer::new(1);
    let body = world.placed[index(key)];
    let before = world.features[index(key)];
    settle_edit(session, &producer, &body, (before, after)).expect("the edit commits");
    producer_ran(&producer, 1).expect("one settlement per edit");
    world.features[index(key)] = after;
}

/// Step 2: one feature edit settles the solid, the mesh and the spatial
/// index in the edit's own revision; nothing else moves.
fn edit_one_feature(home: &Home<Slice>, world: &mut World) {
    let designer = home.session(world.cast.designer).unwrap();
    let before = designer.pin().unwrap();
    let digests = mesh_digests(&designer, &world.placed).unwrap();
    let body = world.placed[index(EDITED)];
    let raised = Features {
        boss: 30,
        ..world.features[index(EDITED)]
    };
    edit(&designer, world, EDITED, raised);
    let after = designer.pin().unwrap();

    let changes = designer
        .diff_commits(before.commit(), after.commit())
        .unwrap();
    assert_eq!(
        changes.len(),
        2,
        "the edit and its outputs are one revision: {changes:?}"
    );
    assert!(changes
        .iter()
        .all(|change| matches!(change.kind, ChangeKind::Updated { .. })));
    assert!(changes.iter().any(|change| change.entity == body.body.id()));
    assert!(changes
        .iter()
        .any(|change| change.entity == body.features[1].id()));

    let oracle = expected(1, EDITED, raised).unwrap();
    let settled = after.read(body.body).unwrap();
    assert_eq!(settled.value(Body::BOUNDS).unwrap(), Some(oracle.bounds));
    assert_eq!(settled.value(Body::VOLUME).unwrap(), Some(oracle.volume));
    let stale = before.read(body.body).unwrap();
    assert_ne!(
        stale.value(Body::VOLUME).unwrap(),
        Some(oracle.volume),
        "the old revision is untouched"
    );

    let raised_area = ([100.0, 100.0, 20.0], [101.0, 101.0, 40.0]);
    assert_eq!(
        keys_meeting(&before, raised_area).unwrap(),
        Vec::<u32>::new()
    );
    assert_eq!(keys_meeting(&after, raised_area).unwrap(), [EDITED]);

    let settled_digests = mesh_digests(&designer, &world.placed).unwrap();
    unaffected_digests_kept(&digests, &settled_digests, &[index(EDITED)]).unwrap();
}

/// Step 3a: a branch edit merges back beside a concurrent main edit, and
/// main is pinned durably as the frontier.
fn fork_merge_and_pin(home: &Home<Slice>, world: &mut World) {
    let designer = home.session(world.cast.designer).unwrap();
    let rework = designer.branches().create("rework").unwrap();
    designer.branches().switch(rework).unwrap();
    let widened = Features {
        base: 40,
        ..world.features[index(BRANCHED)]
    };
    edit(&designer, world, BRANCHED, widened);
    designer.branches().switch(MAIN).unwrap();
    let main_widened = Features {
        base: 33,
        ..world.features[index(CONCURRENT)]
    };
    edit(&designer, world, CONCURRENT, main_widened);
    let review = designer
        .branches()
        .preview_merge(rework, &Resolutions::new())
        .unwrap();
    assert!(
        review.conflicts().is_empty() && !review.fast_forward(),
        "a clean three-way merge"
    );
    designer
        .branches()
        .merge_branch(rework, &Resolutions::new(), None, None)
        .unwrap();
    let merged = designer.read(world.placed[index(BRANCHED)].body).unwrap();
    let oracle = expected(1, BRANCHED, widened).unwrap();
    assert_eq!(
        merged.value(Body::VOLUME).unwrap(),
        Some(oracle.volume),
        "the merge lands the branch's outputs"
    );
    designer.history().bookmark("frontier").unwrap();
}

/// Step 3b: the reviewer's sensitive grant is revoked; live reads and the
/// frontier pin withhold at once. Answers what the reviewer's snapshot
/// pinned before the revocation still shows.
fn revoke_sensitive(home: &Home<Slice>, world: &World) -> Vec<Observed> {
    let reviewer = home.session(world.cast.reviewer).unwrap();
    let watched = world.placed[index(WATCHED)];
    let volume = |row: &worth_query_host::DisclosedEntity<Body>| row.field(Body::VOLUME).cloned();
    assert!(matches!(
        volume(&reviewer.read(watched.body).unwrap()),
        Some(DisclosedField::Value(_))
    ));
    let restricted = reviewer.read(world.placed[index(RESTRICTED_BODY)].body);
    assert!(
        matches!(restricted, Err(Error::NotFound(_))),
        "a restricted row is absent to the reviewer"
    );
    let early = reviewer.pin().unwrap();

    Cast::revoke_reviewer_sensitive(home).unwrap();
    assert_eq!(
        volume(&reviewer.read(watched.body).unwrap()),
        Some(DisclosedField::Withheld)
    );
    let mesh = reviewer.blobs().open(watched.body, Body::MESH).map(|_| ());
    assert!(
        matches!(mesh, Err(Error::Withheld { field: "mesh" })),
        "{mesh:?}"
    );
    reviewer.history().goto_bookmark("frontier").unwrap();
    let frontier = reviewer.pin().unwrap();
    assert_eq!(
        volume(&frontier.read(watched.body).unwrap()),
        Some(DisclosedField::Withheld)
    );
    survey(&early, &world.placed).unwrap()
}

/// Steps 4 and 5: everything readers see, closed cleanly and reopened on a
/// brand-new home whose producer has never run. The healthy reopen
/// settles nothing and every reader sees exactly what it saw before.
fn reboot_and_compare(medium: &Medium, home: Home<Slice>, world: &World) -> Transcript {
    let observe = |home: &Home<Slice>| {
        let designer = home.session(world.cast.designer).unwrap();
        let reviewer = home.session(world.cast.reviewer).unwrap();
        let frontier = home.session(world.cast.reviewer).unwrap();
        frontier.history().goto_bookmark("frontier").unwrap();
        Transcript {
            designer: survey(&designer, &world.placed).unwrap(),
            reviewer: survey(&reviewer, &world.placed).unwrap(),
            frontier: survey(&frontier, &world.placed).unwrap(),
            pinned_before_revocation: Vec::new(),
            designer_spatial: spatial_answers(&designer).unwrap(),
            reviewer_spatial: spatial_answers(&reviewer).unwrap(),
            digests: mesh_digests(&designer, &world.placed).unwrap(),
        }
    };
    let before = observe(&home);
    let home: Home<Slice> = medium.reboot(home);
    let producer = GeometryProducer::new(1);
    let designer = home.session(world.cast.designer).unwrap();
    assert_eq!(reconcile(&designer, &producer, &world.placed).unwrap(), 0);
    producer_ran(&producer, 0).expect("a healthy cold reopen settles nothing");
    meshes_match_oracle(&designer, &world.placed, (&world.features, 1)).unwrap();
    let after = observe(&home);
    assert_eq!(
        before, after,
        "a cold reboot changes nothing any reader sees"
    );
    let edited = [EDITED, BRANCHED, CONCURRENT].map(index);
    let initial = initial_digests(world);
    unaffected_digests_kept(&initial, &after.digests, &edited).unwrap();
    after
}

/// The digests every body's initial mesh has: content addressing makes
/// them a function of the oracle's bytes, read here from a fresh RAM build.
fn initial_digests(world: &World) -> Vec<Option<BlobRef>> {
    let medium = Medium::ram();
    let (home, initial) = build(&medium);
    let designer = home.session(initial.cast.designer).unwrap();
    assert_eq!(initial.placed, world.placed, "builds place identical ids");
    mesh_digests(&designer, &initial.placed).unwrap()
}

/// The whole lifecycle on `medium`.
pub fn run(medium: &Medium) -> Transcript {
    let (home, mut world) = build(medium);
    edit_one_feature(&home, &mut world);
    fork_merge_and_pin(&home, &mut world);
    let pinned_before_revocation = revoke_sensitive(&home, &world);
    let transcript = reboot_and_compare(medium, home, &world);
    Transcript {
        pinned_before_revocation,
        ..transcript
    }
}

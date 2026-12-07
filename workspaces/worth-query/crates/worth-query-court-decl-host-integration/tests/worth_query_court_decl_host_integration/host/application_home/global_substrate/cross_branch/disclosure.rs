//! A principal without the projection's ability learns nothing about other
//! branches. Two Homes differ only in whether a secret branch contributes to a
//! key the public branch also contributes to; a principal confined to the
//! public branch observes byte-identical results and receipts in both.
use super::super::world::*;
use super::{cut, enable_key, opened};
use worth_query_host::facade::branches::BranchEntry;
use worth_query_host::SessionGlobalDenial;

const LEFT: &str = KEYS[0];

struct Paired {
    world: World,
    public: BranchEntry,
}

/// Main seeds the left grant disabled, so neither cut branch contributes to
/// it until its holder enables it. Only the secret branch's commit differs.
fn paired(secret_contributes: bool) -> Paired {
    let world = opened(None, true);
    let owner = world.session(OWNER);
    for (key, capacity) in [(LEFT, 5), (KEYS[1], 6)] {
        owner
            .global()
            .run(set(&owner, key, capacity))
            .expect("the owner raises each capacity so every fork fits");
    }
    let public = cut(&world, "public").unwrap();
    let secret = cut(&world, "secret").unwrap();
    enable_key(
        &world.session(BRANCH_ONLY).on_branch(secret.branch()),
        LEFT,
        secret_contributes,
    )
    .expect("the holder commits on the secret branch");
    drop(owner);
    Paired { world, public }
}

/// Everything the confined principal sees on the public branch, as bytes.
fn confined_observations(paired: &Paired) -> Vec<String> {
    let session = paired
        .world
        .session(BRANCH_ONLY)
        .on_branch(paired.public.branch());
    let committed = session
        .run(super::super::schema::branched::EnableGrant {
            key: LEFT.to_owned(),
            enabled: true,
        })
        .expect("the holder enables the shared key on the public branch");
    let mut observed = vec![
        format!(
            "commit {} {:?}",
            committed.revision().ordinal(),
            committed.result()
        ),
        format!("grant {}", branch_has_grant(&session)),
        format!(
            "global {:?}",
            session.global().snapshot().unwrap().rev().sequence()
        ),
    ];
    for key in [LEFT, KEYS[1], "absent"] {
        let read = session
            .global()
            .cross_branch(&paired.world.projection, &key.to_owned());
        assert!(
            matches!(read, Err(SessionGlobalDenial::CrossBranchDisclosureDenied)),
            "{key}: {read:?}"
        );
        observed.push(format!("{key} {read:?}"));
    }
    observed
}

fn authorized_count(paired: &Paired) -> usize {
    paired
        .world
        .session(READER)
        .on_branch(paired.public.branch())
        .global()
        .cross_branch(&paired.world.projection, &LEFT.to_owned())
        .expect("the reader holds the projection's ability on the left setting")
        .referenced_by
}

#[test]
fn a_confined_principal_observes_identical_results_whether_or_not_a_secret_branch_shares_its_key() {
    let without = paired(false);
    let with = paired(true);
    assert_eq!(
        confined_observations(&without),
        confined_observations(&with),
        "the secret branch's contribution is invisible to the confined principal"
    );
    assert_eq!(
        (authorized_count(&without), authorized_count(&with)),
        (1, 2),
        "the two Homes really differ for a principal holding the ability"
    );
}

#[test]
fn a_principal_authorized_on_one_home_cannot_read_another_homes_projection() {
    let own = paired(false);
    let other = paired(true);
    let session = own.world.session(READER);
    assert_eq!(
        session
            .global()
            .cross_branch(&own.world.projection, &LEFT.to_owned())
            .expect("the reader holds the ability on its own Home")
            .referenced_by,
        0,
        "no branch of its own Home enables the left grant"
    );
    let foreign = session
        .global()
        .cross_branch(&other.world.projection, &LEFT.to_owned());
    assert!(
        matches!(
            foreign,
            Err(SessionGlobalDenial::CrossBranchDisclosureDenied)
        ),
        "another Home's projection answers no principal of this one: {foreign:?}"
    );
}

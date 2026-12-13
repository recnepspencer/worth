//! Break glass stays confined: an elevation targets no branch but the one
//! it is broken on, never grants a right whose effect outlasts it (break
//! glass, protect, approve, fork), and two elevations taken at one instant
//! are two grants, never one overwriting the other.

use worth_authz::{Ability, GrantTarget, Rights};
use worth_home::BreakGlassRequest;
use worth_id::BranchId;
use worth_relational::Error;

use super::emergency_elevation::{request, responder_home, sees, TTL};

fn refused(request: &BreakGlassRequest) -> bool {
    let (home, _, _) = responder_home(true);
    matches!(
        home.activate_break_glass(request),
        Err(Error::BreakGlass(_))
    )
}

#[test]
fn an_elevation_targets_no_branch_but_its_own() {
    let elsewhere = BreakGlassRequest {
        target: GrantTarget::Branch(BranchId::new(7)),
        rights: Rights::of(&[Ability::Enter]),
        ..request(TTL)
    };
    assert!(refused(&elsewhere));
}

#[test]
fn an_elevation_never_grants_a_right_that_outlasts_it() {
    for ability in [
        Ability::BreakGlass,
        Ability::Protect,
        Ability::Approve,
        Ability::Fork,
    ] {
        let lasting = BreakGlassRequest {
            target: GrantTarget::Branch(worth_relational::MAIN),
            rights: Rights::of(&[ability]),
            ..request(TTL)
        };
        assert!(refused(&lasting), "{ability:?} outlasts the elevation");
    }
}

#[test]
fn two_elevations_at_one_instant_are_two_grants() {
    let (home, _, sealed) = responder_home(true);
    let read = home.activate_break_glass(&request(TTL)).unwrap();
    let write = home
        .activate_break_glass(&BreakGlassRequest {
            rights: Rights::of(&[Ability::Write]),
            ..request(TTL)
        })
        .unwrap();
    assert_ne!(read.grant.id(), write.grant.id());
    assert!(sees(&home, sealed), "the second never overwrote the first");
}

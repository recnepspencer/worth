//! A grant that starts later changes what its audience may see at its
//! start, so a memo entry made before it is never served after it: the
//! view's disclosure fingerprint moves at the start, for a deny and an
//! allow alike.

use cad_graph_court::SCOPE;
use worth_authz::{Ability, Grant, GrantEffect, GrantTarget, Rights};
use worth_id::{EntityId, TableId};
use worth_relational::{MemoRequest, MemoTag, Reproducibility, MAIN};
use worth_value::{Timestamp, Value};

use super::court_home::Court;
use super::reconcile_and_memo::{tags, LIMITED, RECIPE};

const BASELINE: EntityId = EntityId::new(TableId::new(98), 32, 0);
const STARTING: EntityId = EntityId::new(TableId::new(98), 33, 0);

/// Whether `LIMITED` sees a face before and after a grant of `effect`
/// starting at a later instant, and how its memo entry is tagged each time.
fn across_a_starting_grant(
    effect: fn(EntityId, EntityId, Rights, GrantTarget) -> Grant,
) -> [(Vec<Value>, MemoTag); 3] {
    let court = Court::new();
    let face = court.face(3);
    let start = Timestamp::from_unix_micros(9_000_000);
    let read = || Rights::of(&[Ability::Read]);
    court
        .home
        .act(MAIN, |tx| {
            tx.set_principal(LIMITED, true)?;
            let starting = effect(STARTING, LIMITED, read(), GrantTarget::Scope(SCOPE));
            if starting.effect() == GrantEffect::Deny {
                tx.grant(&Grant::allow(
                    BASELINE,
                    LIMITED,
                    read(),
                    GrantTarget::Scope(SCOPE),
                ))?;
            }
            tx.grant(&starting.starting_at(start))
        })
        .unwrap();
    let request = MemoRequest::new(RECIPE, [6; 32], Reproducibility::Exact);
    let memo = || {
        let view = court.home.view(MAIN, LIMITED, None).unwrap();
        let before = view.disclosure_fingerprint().unwrap();
        let memoized = court.home.memoized(&view, request, |view| tags(view, face));
        (before, memoized.unwrap())
    };
    let (early, first) = memo();
    let (_, second) = memo();
    court
        .clock
        .advance(std::time::Duration::from_secs(10))
        .unwrap();
    let (late, third) = memo();
    assert_ne!(early, late, "the start changes what the view discloses");
    [first, second, third]
}

#[test]
fn a_memo_entry_is_not_reused_once_a_deny_grant_has_started() {
    let visible = vec![Value::Bool(true)];
    assert_eq!(
        across_a_starting_grant(Grant::deny),
        [
            (visible.clone(), MemoTag::Produced),
            (visible, MemoTag::Reused),
            (Vec::new(), MemoTag::Produced),
        ]
    );
}

#[test]
fn a_memo_entry_is_not_reused_once_an_allow_grant_has_started() {
    assert_eq!(
        across_a_starting_grant(Grant::allow),
        [
            (Vec::new(), MemoTag::Produced),
            (Vec::new(), MemoTag::Reused),
            (vec![Value::Bool(true)], MemoTag::Produced),
        ]
    );
}

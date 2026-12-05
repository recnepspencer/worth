//! A view refuses, by kind, a read its relation, key, owner or access does not
//! support.
use std::error::Error;

use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestMutationDenial as Request,
    primary_graph::{
        FragmentDenial, MutationHandlerExecutionDenial,
        WorthQueryInvariantProjectionTraversalDenial,
        WorthQueryInvariantProjectionTraversalDenialKind as Kind,
    },
    WorthQuerySessionRunDenial as Run,
};

use super::probe::*;
use super::{RunDenial, Sketches, Store};

const DOORS: [Door; 2] = [Door::ByKey, Door::All];

/// One element under the probed sketch.
fn probed(label: &str) -> Sketches {
    let sketches = Sketches::open(Store::Memory, label);
    sketches.draw(1, &[PROBED_KEY]);
    sketches
}

fn ask(sketches: &Sketches, door: Door, asked: Asked) -> Result<(), RunDenial> {
    let probe = Probe {
        sketch: 1,
        door,
        asked,
    };
    sketches.session().run(probe).map(drop)
}

fn refused(ended: Result<(), RunDenial>) -> Kind {
    let denial = ended.expect_err("the read is refused");
    let Run::Request(request_denial) = &denial else {
        panic!("a handler refusal: {denial:?}");
    };
    let Request::Handler(MutationHandlerExecutionDenial::Handler(cause)) = request_denial.as_ref()
    else {
        panic!("a handler refusal: {denial:?}");
    };
    let fragment = cause.source().and_then(<dyn Error>::downcast_ref);
    let Some(FragmentDenial::Read(cause)) = fragment else {
        panic!("a refused fragment read: {denial:?}");
    };
    cause
        .source()
        .and_then(<dyn Error>::downcast_ref::<WorthQueryInvariantProjectionTraversalDenial>)
        .unwrap_or_else(|| panic!("a refused traversal: {denial:?}"))
        .kind()
        .clone()
}

#[test]
fn an_unowned_relation_has_no_owned_key() {
    let sketches = probed("unowned");
    for door in DOORS {
        let ended = ask(&sketches, door, Asked::Unowned);
        assert_eq!(refused(ended), Kind::OwnedKeyNotDeclared, "{door:?}");
    }
}

#[test]
fn a_key_of_another_type_is_rejected() {
    let sketches = probed("mistyped");
    let ended = ask(&sketches, Door::ByKey, Asked::MistypedKey);
    assert_eq!(refused(ended), Kind::OwnedKeyRejected);
}

#[test]
fn an_owner_observed_by_another_home_is_foreign() {
    let (home, another) = (probed("home"), probed("another"));
    for door in DOORS {
        ask(&another, door, Asked::Owned).expect("the owning Home reads its sketch");
        assert!(observed_a_sketch_on_this_thread());
        let ended = ask(&home, door, Asked::OwnerOfAnotherHome);
        assert_eq!(refused(ended), Kind::ForeignIdentity, "{door:?}");
    }
}

#[test]
fn an_operation_granted_only_the_relation_or_only_the_key_reads_neither_door() {
    let sketches = probed("ungranted");
    for door in DOORS {
        ask(&sketches, door, Asked::Owned).expect("both grants admit the read");
        let (sketch, session) = (1, sketches.session());
        let ended = session.run(ProbeUngrantedRelation { sketch, door });
        assert_eq!(
            refused(ended.map(drop)),
            Kind::UndeclaredDecisionTarget,
            "{door:?} without the relation"
        );
        let ended = session.run(ProbeUngrantedKey { sketch, door });
        assert_eq!(
            refused(ended.map(drop)),
            Kind::UndeclaredDecisionTarget,
            "{door:?} without the key column"
        );
    }
}

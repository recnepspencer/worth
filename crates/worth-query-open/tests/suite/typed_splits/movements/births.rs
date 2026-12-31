//! What a birth under a taken name says of the row that holds it.

use worth_id::EntityId;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsDraftAdvancedExt;
use worth_relational::{Error as Refused, NameHolder};
use worth_value::PersistentNameId;

use super::super::VIEWER;
use super::*;

#[test]
fn duplicate_birth_discloses_only_a_readable_holder() {
    let home = open(&RamDisk::new());
    let (s, _, [_, a, _]) = setup(&home);
    let hidden = private_row(&home, &s);
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    let name = edit(&s, |w| Ok(w.name_entity(hidden, "lot.names", b"guess")?.0)).unwrap();
    let taken = || taken(edit(&peer, |w| w.name_entity(a, "lot.names", b"guess")));
    assert_eq!(
        taken(),
        (name.id(), a.id()),
        "the refusal names the new holder"
    );
    assert_eq!(peer.pin().unwrap().name_of(a.id()).unwrap(), None);
    grant(
        &home,
        ("disclose", peer.principal()),
        VIEWER,
        GrantTarget::Scope(SECRET),
    );
    assert_eq!(taken(), (name.id(), hidden.id()));
    assert_eq!(s.pin().unwrap().name_of(hidden.id()).unwrap(), Some(name));
}

/// The taken name and the holder a refused birth says it is on.
fn taken<T: std::fmt::Debug>(outcome: Result<T, Error>) -> (PersistentNameId, EntityId) {
    if let Err(error) = &outcome
        && let worth_query_runtime::ErrorInner::Relational(inner) =
            worth_query_runtime::error_inner(error)
        && let Refused::DuplicateBirth {
            identity, first, ..
        } = &**inner
        && let NameHolder::Entity(holder) = **first
    {
        return (*identity, holder);
    }
    panic!("not a taken name: {outcome:?}")
}

#[test]
fn a_row_deny_hides_only_the_withheld_occurrence() {
    let home = open(&RamDisk::new());
    let (s, _, [_, a, hidden]) = setup(&home);
    let peer = home.session(principal(&home, "peer", EDITOR)).unwrap();
    let (name, _) = edit(&s, |w| w.name_entity(hidden, "lot.names", b"guess")).unwrap();
    deny_read(&home, &peer, hidden);
    let attempt = |key: &[u8]| edit(&peer, |w| w.name_entity(a, "lot.names", key));
    assert_eq!(taken(attempt(b"guess")), (name.id(), a.id()));
    edit(&s, |w| w.delete(hidden)).unwrap();
    assert_eq!(taken(attempt(b"guess")), (name.id(), a.id()));
    let (fresh, _) = attempt(b"fresh").unwrap();
    assert_eq!(s.pin().unwrap().name_of(a.id()).unwrap(), Some(fresh));
}

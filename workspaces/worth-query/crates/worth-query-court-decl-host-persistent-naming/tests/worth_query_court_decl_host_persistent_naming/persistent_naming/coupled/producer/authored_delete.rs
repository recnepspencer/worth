//! Plain authored deletes after recorded name probes with a Member-reading
//! producer installed. The nested member is removed before its direct owner.
use super::*;
use installation::PiecesProducers;
use outputs::Outcome;
use worth_query_host::facade::runtime::ExecutionAllocationPolicy;

const MEMBERS: [&str; 2] = ["direct", "nested"];

#[test]
fn source_scope_cascade_allows_successive_authored_member_deletes() {
    authored_deletes(PiecesProducers::SourceOwned);
}

#[test]
fn independent_ownership_allows_successive_authored_member_deletes() {
    authored_deletes(PiecesProducers::Independent);
}

fn authored_deletes(producers: PiecesProducers) {
    let location = world::home::location();
    let token = location.to_str().unwrap().to_owned();
    let mut world = installation::with_producers(producers, || World::open_directory(location));

    let direct = member_identity(&world, "direct").expect("seeded direct member");
    let nested = member_identity(&world, "nested").expect("seeded nested member");
    let foreign = member_identity(&world, "foreign").expect("seeded foreign member");

    record_probes(&world, &token);
    assert_eq!(member_identity(&world, "direct"), Some(direct));
    assert_eq!(member_identity(&world, "nested"), Some(nested));
    world.checkpoint();

    delete_member(&world, "nested");
    assert_eq!(member_identity(&world, "nested"), None);
    assert_eq!(member_identity(&world, "direct"), Some(direct));

    delete_member(&world, "direct");
    assert_deleted(&world, foreign);

    installation::with_producers(producers, || world.crash_and_reopen());
    assert_deleted(&world, foreign);
}

fn record_probes(world: &World, token: &str) {
    let first = record_probe(world, token, 0);
    let names = MEMBERS.map(|member| named(&first, member));
    for (member, name) in MEMBERS.into_iter().zip(names) {
        probe::hold(token, member, name);
    }

    for ordinal in 1..6 {
        let seen = record_probe(world, token, ordinal);
        for (member, name) in MEMBERS.into_iter().zip(names) {
            assert_eq!(named(&seen, member), name);
            assert_eq!(
                outputs::resolution(&seen, member),
                &outputs::resolved_to(member, member)
            );
        }
    }
}

fn record_probe(world: &World, token: &str, ordinal: u64) -> Vec<probe::Observation> {
    let outcome = world
        .request()
        .advanced()
        .mutate(probe::Intent {
            token: token.to_owned(),
            keys: keys(&MEMBERS),
            value: 100 + ordinal,
        })
        .without_source()
        .idempotency(&format!("probe:{ordinal}"))
        .execute_in_program(&world.host, ExecutionAllocationPolicy::SystemAllocation)
        .unwrap();
    assert!(
        matches!(outcome, Outcome::Committed { .. }),
        "probe {ordinal}: {outcome:?}"
    );
    probe::take(token)
}

fn assert_deleted(world: &World, foreign: (u32, u64, u32)) {
    assert_eq!(member_identity(world, "nested"), None);
    assert_eq!(member_identity(world, "direct"), None);
    assert_eq!(member_identity(world, "foreign"), Some(foreign));
    assert_eq!(world.model_value("a"), 105);
}

fn member_identity(world: &World, key: &str) -> Option<(u32, u64, u32)> {
    world::member_identity(&world.host, world.host.current_world(), key)
}

fn delete_member(world: &World, key: &str) {
    let outcome = world
        .request()
        .advanced()
        .mutate(delete::Intent {
            key: key.to_owned(),
        })
        .without_source()
        .idempotency(&format!("delete:{key}"))
        .execute_in_program(&world.host, ExecutionAllocationPolicy::SystemAllocation)
        .unwrap();
    assert!(
        matches!(outcome, Outcome::Committed { .. }),
        "{key}: {outcome:?}"
    );
}

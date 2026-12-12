//! A cold fork writes the same bounded delta at both scales. The only
//! cold grant pages admission needs are on the caller's index paths.
use super::super::fixture::{part, Edit};
use super::*;
use worth_query_host::EntityId;

fn measure(size: u64) -> u64 {
    let disk = RamDisk::new();
    let (owner, head) = {
        let home = open_on(RamMedia::new(&disk), config());
        let owner = principal(&home, "owner", OWNER);
        let session = home.session(owner).unwrap();
        session
            .act::<Edit, _>(Run::Fresh, owner, None, |draft| {
                for i in 0..size {
                    draft.insert(part(&format!("w{i}"), 1, 1))?;
                }
                Ok(())
            })
            .and_then(Acted::executed)
            .unwrap();
        let g = home.governance();
        for i in 0..size {
            let subject = EntityId::new(owner.table(), i + 100, 0);
            g.grant(&Grant::allow(
                g.grant_id(&i.to_le_bytes()),
                subject,
                Rights::of(&[Ability::Enter]),
                GrantTarget::Branch(MAIN),
            ))
            .unwrap();
        }
        home.checkpoint().unwrap();
        (owner, session.expected_head().unwrap().head())
    };
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(owner).unwrap();

    let cold = home.storage().cache_stats().misses;
    let before = home.media_counters();
    let branch = home.fork_environment(&session, "rollout").unwrap();
    let media = home.media_counters().since(&before);
    let misses = home.storage().cache_stats().misses - cold;
    let bytes = media.write_bytes;
    assert!(
        misses < 32 && media.syncs() > 0 && bytes > 0,
        "rows={size} grants={size} misses={misses} {media:?}"
    );
    session.branches().switch(branch).unwrap();
    assert_eq!(session.expected_head().unwrap().head(), head);
    bytes
}

#[test]
fn fork_cost_is_independent_of_workers_and_grants() {
    assert_eq!(measure(10), measure(1_000));
}

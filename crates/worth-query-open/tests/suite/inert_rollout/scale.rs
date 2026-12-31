//! A cold fork writes the same bounded delta at both scales. The only
//! cold grant pages admission needs are on the caller's index paths.
use super::super::fixture::{text, CadOp, CadOps, EditCad};
use super::*;
use worth_query_decl::EntityId;

fn measure(size: u64) -> u64 {
    let disk = RamDisk::new();
    let (owner, head) = {
        let home = open_on(RamMedia::new(&disk), config());
        let owner = principal(&home, "owner", OWNER);
        let session = home.session(owner).unwrap();
        session
            .act(Run::fresh(EditCad {
                batch: CadOps {
                    ops: (0..size)
                        .map(|i| CadOp::InsertPart {
                            scope: None,
                            name: text(&format!("w{i}")),
                            x: 1,
                            y: 1,
                            cost: None,
                            notes: None,
                        })
                        .collect(),
                },
            }))
            .and_then(Acted::executed)
            .unwrap();
        for i in 0..size {
            let subject = EntityId::new(owner.table(), i + 100, 0);
            home.govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(&i.to_le_bytes()),
                    subject,
                    Rights::of(&[Ability::Enter]),
                    GrantTarget::Branch(MAIN),
                ))
            })
            .unwrap();
        }
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        (owner, session.branch_head().unwrap().head())
    };
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(owner).unwrap();

    let cold = worth_query_ops::OpsHome::new(&home).cache_stats().misses;
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let branch = worth_query_ops::OpsHome::new(&home)
        .fork_environment(&session, "rollout")
        .unwrap();
    let media = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&before);
    let misses = worth_query_ops::OpsHome::new(&home).cache_stats().misses - cold;
    let bytes = media.write_bytes;
    assert!(
        misses < 32 && media.syncs() > 0 && bytes > 0,
        "rows={size} grants={size} misses={misses} {media:?}"
    );
    session.branches().switch(branch).unwrap();
    assert_eq!(session.branch_head().unwrap().head(), head);
    bytes
}

#[test]
fn fork_cost_is_independent_of_workers_and_grants() {
    assert_eq!(measure(10), measure(1_000));
}

use std::io::Write;

fn allocated(work: impl FnOnce()) -> u64 {
    allocation_counter::measure(work).bytes_total
}

// RamMedia::sync clones the entire WAL. Use the filesystem so the
// allocator observes the operation, independent of WAL prefix length.
fn on_disk<const N: usize>(
    name: &str,
    work: impl FnOnce(worth_query_open::FsMedia) -> [u64; N],
) -> [u64; N] {
    let mut measured = [0; N];
    super::super::directory_open::in_directory(name, |path| {
        std::fs::create_dir(path).unwrap();
        measured = work(worth_query_open::FsMedia::open(path).unwrap());
    });
    measured
}

fn forks(grants: u64, group: bool, siblings: usize) -> [u64; 2] {
    on_disk(&format!("fork-{grants}-{group}-{siblings}"), |media| {
        let home = open_on(media, config());
        let who = principal(&home, "owner", OWNER);
        let session = home.session(who).unwrap();
        let subject = if group {
            let group = home.govern(|tx| tx.set_principal(b"team", true)).unwrap().0;
            home.govern(|tx| tx.set_member(who, group, true)).unwrap();
            group
        } else {
            who
        };
        for i in 0..grants {
            home.govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(&i.to_le_bytes()),
                    subject,
                    Rights::of(&[Ability::Fork, Ability::Enter]),
                    GrantTarget::Branch(MAIN),
                ))
            })
            .unwrap();
        }
        for i in 0..siblings {
            worth_query_ops::OpsHome::new(&home)
                .fork_environment(&session, &format!("s{i}"))
                .unwrap();
        }
        let mut new = MAIN;
        let fork = allocated(|| {
            new = worth_query_ops::OpsHome::new(&home)
                .fork_environment(&session, "measured")
                .unwrap()
        });
        let switch = allocated(|| session.branches().switch(new).unwrap());
        writeln!(
            std::io::stderr().lock(),
            "grants={grants} group={group} siblings={siblings} fork={fork} switch={switch}"
        )
        .unwrap();
        [fork, switch]
    })
}

#[test]
fn admission_with_redundant_personal_and_group_grants() {
    let pairs = [false, true].map(|group| [10, 1000].map(|n| forks(n, group, 0)));
    for [small, large] in pairs {
        assert!(
            large[0] <= small[0] * 2 && large[1] <= small[1] * 2,
            "{small:?} {large:?}"
        );
    }
}

#[test]
fn fork_and_first_switch_share_sibling_authority() {
    let samples = [1, 10, 100].map(|n| forks(100, false, n));
    let catalog = [10, 100, 1000].map(|n| forks(0, false, n));
    for [small, _, large] in [samples, catalog] {
        assert!(
            large[0] <= small[0] * 2 && large[1] <= small[1] * 2,
            "{small:?} {large:?}"
        );
    }
}

fn retirement(size: u64) -> [u64; 3] {
    on_disk(&format!("retire-{size}"), |media| {
        use super::super::effects_and_schedules::{
            enroll, Edit, Ops, OpsEditOp, OpsHooks, OpsNotifyOp, SendEffect,
        };
        let config = worth_query_open::HomeConfig::new(
            super::super::fixture::HOME,
            clock(),
            worth_query_open::CursorKey::new([7; 32]),
        );
        let home = worth_query_open::HomeBuilder::<Ops>::new(media, config)
            .provide(OpsHooks::default())
            .open()
            .unwrap()
            .0;
        let actor = enroll(&home, "editor");
        let session = home.session(actor).unwrap();
        let row = ticket(&session);
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"delete"),
                actor,
                Rights::of(&[Ability::Delete]),
                GrantTarget::Branch(MAIN),
            ))
        })
        .unwrap();
        let send = |count| {
            session
                .act(Run::fresh(SendEffect {
                    ops: worth_query_decl::BoundedVec::new(
                        (0..count)
                            .map(|i| OpsNotifyOp::SendOpsEffect { operation: i })
                            .collect(),
                    )
                    .unwrap(),
                }))
                .and_then(Acted::executed)
                .unwrap();
        };
        send(size);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        let gesture = session.begin_gesture().unwrap();
        let cancel = allocated(|| gesture.cancel().unwrap());
        let gesture = session.begin_gesture().unwrap();
        gesture
            .act(Run::fresh(Edit::one(OpsEditOp::SetTicketSent {
                ticket: row,
                sent: 1,
            })))
            .and_then(Acted::executed)
            .unwrap();
        let adopt = allocated(|| {
            gesture.adopt(None).unwrap();
        });
        let preview = worth_query_ops::OpsHome::new(&home)
            .fork_environment(&session, "retire")
            .unwrap();
        session.branches().switch(preview).unwrap();
        send(1);
        session.branches().switch(MAIN).unwrap();
        let delete = allocated(|| session.branches().delete("retire").unwrap());
        writeln!(
            std::io::stderr().lock(),
            "ledger={size} cancel={cancel} adopt={adopt} delete={delete}"
        )
        .unwrap();
        [cancel, adopt, delete]
    })
}

#[test]
fn retirement_cost_excludes_other_origins() {
    let [small, large] = [100, 1000].map(retirement);
    for (a, b) in small.into_iter().zip(large) {
        assert!(b <= a * 2, "{small:?} {large:?}");
    }
}

fn expired_denies(count: u64) -> [[u64; 3]; 2] {
    use worth_query_decl::Timestamp;
    use worth_query_open::FsMedia;
    let mut samples = [[0; 3]; 2];
    super::super::directory_open::in_directory(&format!("expired-{count}"), |path| {
        std::fs::create_dir(path).unwrap();
        let open = || open_on(FsMedia::open(path).unwrap(), config());
        let who = {
            let home = open();
            let who = principal(&home, "owner", OWNER);
            for i in 0..count {
                let deny = Grant::deny(
                    worth_query_host::grant_named(&i.to_le_bytes()),
                    who,
                    Rights::of(&[Ability::Fork]),
                    GrantTarget::Branch(MAIN),
                );
                home.govern(|tx| tx.grant(&deny.expiring_at(Timestamp::from_unix_micros(900_000))))
                    .unwrap();
            }
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            who
        };
        let home = open();
        let session = home.session(who).unwrap();
        let misses = || worth_query_ops::OpsHome::new(&home).cache_stats().misses;
        let before = misses();
        let mut branch = MAIN;
        let fork = allocation_counter::measure(|| {
            branch = worth_query_ops::OpsHome::new(&home)
                .fork_environment(&session, "preview")
                .unwrap();
        });
        let middle = misses();
        let switch = allocation_counter::measure(|| session.branches().switch(branch).unwrap());
        samples = [
            [fork.bytes_total, fork.count_total, middle - before],
            [switch.bytes_total, switch.count_total, misses() - middle],
        ];
        writeln!(
            std::io::stderr().lock(),
            "expired={count} [bytes, allocations, misses] {samples:?}"
        )
        .unwrap();
    });
    samples
}

#[test]
fn expired_denies_do_not_load_the_grant_history_on_cold_fork_or_switch() {
    let [small, large] = [10, 1000].map(expired_denies);
    for ([bytes, allocations, misses], [b, a, m]) in small.into_iter().zip(large) {
        assert!(
            b <= bytes * 2 && a <= allocations * 2 && m <= misses + 12,
            "{small:?} {large:?}"
        );
    }
}

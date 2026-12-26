//! Run with cargo test --release -p worth-relational strict_throughput -- --ignored --nocapture
use std::io::Write;
use std::sync::Barrier;
use std::time::Duration;
use worth_authz::{Ability, FieldPolicy};
use worth_home::Home;
use worth_relational::{AspectDecl, Schema, MAIN};
use worth_store::FsMedia;
use worth_value::{Clock, SystemClock, Value};

use super::fixture::{admit, clock, config, principal, LABEL, NODE, SCOPE};

#[test]
#[ignore = "measures local filesystem durability latency"]
fn concurrent_strict_throughput() -> std::io::Result<()> {
    for renew in [false, true] {
        for clients in [1, 8, 32, 64] {
            measure(clients, renew)?;
        }
    }
    Ok(())
}

fn measure(clients: usize, renew: bool) -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "worth-strict-{}-{clients}-{renew}",
        std::process::id()
    ));
    std::fs::create_dir(&dir)?;
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .build()
        .unwrap();
    let (home, _) = Home::open(FsMedia::open(&dir).unwrap(), schema, config(&clock())).unwrap();
    let actor = principal(1);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    let (subjects, _) = home
        .act(MAIN, |tx| {
            (0..clients)
                .map(|_| {
                    let id = tx.create(NODE, 0, SCOPE)?;
                    tx.set_principal(id, true)?;
                    Ok(id)
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .unwrap();
    let mut setup = home.begin(MAIN, Some(actor.into())).unwrap();
    for &subject in &subjects {
        home.acquire_lease(&mut setup, subject, actor, None, Duration::from_secs(1))
            .unwrap();
    }
    home.commit(setup).into_result().unwrap();

    let rounds = (512 / clients).max(32);
    let start = Barrier::new(clients + 1);
    let owner = home;
    let home = &owner;
    let before = home.media_counters();
    let timer = SystemClock::default();
    let elapsed = std::thread::scope(|scope| {
        let start = &start;
        for subject in subjects {
            scope.spawn(move || {
                start.wait();
                for n in 0..rounds {
                    let mut tx = home.begin(MAIN, renew.then_some(actor.into())).unwrap();
                    if renew {
                        home.renew_lease(&mut tx, subject, 1, Duration::from_secs(n as u64 + 2))
                            .unwrap();
                    } else {
                        tx.put(subject, LABEL, vec![Value::Int(n as i64)]).unwrap();
                    }
                    assert!(home.commit(tx).into_result().unwrap().changed());
                }
            });
        }
        let at = timer.monotonic();
        start.wait();
        at
    });
    let seconds = timer
        .monotonic()
        .saturating_duration_since(elapsed)
        .as_secs_f64();
    let after = home.media_counters();
    let ops = clients * rounds;
    writeln!(std::io::stdout(), "renew={renew} clients={clients} ops={ops} seconds={seconds:.4} ops/s={:.1} full_syncs={} replaces={}",
        ops as f64 / seconds, after.full_syncs - before.full_syncs, after.atomic_replaces - before.atomic_replaces)?;
    drop(owner);
    std::fs::remove_dir_all(dir)
}

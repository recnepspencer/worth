//! A commit's account (actor, time, summary) is recorded in the commit
//! itself: it is read back from the WAL after a crash and from the commit
//! page after a checkpoint, and it is disclosed only to a reader of the
//! branch, with the actor withheld without read-sensitive there.

use worth_authz::{Ability, DisclosedField, Grant, GrantTarget, Rights};
use worth_id::{EntityId, TableId};
use worth_relational::{CommitMeta, Error, Home, Tx, MAIN, MAX_COMMIT_SUMMARY};
use worth_store::RamDisk;
use worth_value::{Timestamp, Value};

use super::fixture::{admit, clock, label, open, principal, schema, SCOPE};

const AUTHOR: u64 = 30;
const READER: u64 = 31;

fn account(summary: &str) -> CommitMeta {
    CommitMeta {
        actor: principal(AUTHOR),
        at: Timestamp::from_unix_micros(77),
        summary: summary.into(),
    }
}

fn noted(home: &Home, summary: &str) {
    home.act(MAIN, |tx: &mut Tx| {
        label(tx, summary, 1);
        tx.note(account(summary))
    })
    .unwrap();
}

/// Lets `READER` read `MAIN` itself, and read-sensitive when `sensitive`.
fn reader_of_main(home: &Home, sensitive: bool) {
    admit(home, principal(READER), SCOPE, &[Ability::Read]);
    let mut rights = vec![Ability::Enter, Ability::Read];
    if sensitive {
        rights.push(Ability::ReadSensitive);
    }
    home.act(MAIN, |tx| {
        let grant = EntityId::new(TableId::new(95), 1 + u64::from(sensitive), 0);
        tx.grant(&Grant::allow(
            grant,
            principal(READER),
            Rights::of(&rights),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
}

fn summaries(home: &Home) -> Vec<(String, DisclosedField)> {
    let view = home.view(MAIN, principal(READER), None).unwrap();
    let log = view.commit_log(None, 10, 64).unwrap();
    (log.commits.into_iter())
        .map(|account| (account.summary, account.actor))
        .collect()
}

#[test]
fn an_account_survives_a_checkpoint_and_a_crash() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    reader_of_main(&home, true);
    noted(&home, "paged");
    home.checkpoint().unwrap();
    noted(&home, "logged");
    let before = summaries(&home);
    disk.crash();
    drop(home);
    let reopened = open(&disk, schema(), &clock);
    let after = summaries(&reopened);
    let actor = DisclosedField::Value(Value::Entity(principal(AUTHOR)));
    assert_eq!(
        after,
        vec![("logged".into(), actor.clone()), ("paged".into(), actor)],
        "the page and the log both hold the account"
    );
    assert_eq!(after, before);
}

#[test]
fn the_actor_is_withheld_without_read_sensitive_and_all_without_read() {
    let home = super::fixture::home();
    noted(&home, "hidden");
    let view = home.view(MAIN, principal(READER), None).unwrap();
    assert_eq!(view.commit_meta().unwrap(), None, "no read on the branch");
    reader_of_main(&home, false);
    let shown = summaries(&home);
    assert_eq!(shown, vec![("hidden".into(), DisclosedField::Withheld)]);
}

#[test]
fn a_summary_past_the_bound_is_refused() {
    let home = super::fixture::home();
    let long = "x".repeat(MAX_COMMIT_SUMMARY + 1);
    let refused = home.act(MAIN, |tx| {
        label(tx, "long", 1);
        tx.note(account(&long))
    });
    assert!(matches!(refused, Err(Error::Schema(_))), "{refused:?}");
}

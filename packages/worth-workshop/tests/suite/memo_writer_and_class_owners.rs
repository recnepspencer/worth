//! A consumer built on the two facades alone: a producer host persists its
//! readings through a memo writer without holding the home, and a clerk
//! who reads one partition sees each changed ticket's desk exactly as that
//! side of the change discloses it.

use crate::suite::one_job::{answered, SaveOnce};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, Rights,
    ScopeKey, Timestamp, WorthAction, WorthEntity,
};
use worth_query_host::{
    Acted, ChangeKind, ClassOwner, Error, Grant, GrantTarget, Home, HomeId, PinnedSnapshot, Run,
    Session, SnapshotRead, MAIN,
};
use worth_query_open::{HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{MemoWriter, OpsHome, OpsReadExt, PinnedSnapshotOpsExt};

type Test = Result<(), Box<dyn std::error::Error>>;

#[derive(WorthEntity)]
#[worth(name = "shop.desk")]
pub struct Desk {
    pub name: BoundedString<16>,
}

#[derive(WorthEntity)]
#[worth(name = "shop.ticket", disclosed_with = Desk)]
pub struct Ticket {
    pub desk: EntityRef<Desk>,
    pub hours: i64,
}

#[derive(WorthEntity)]
#[worth(name = "shop.label")]
pub struct Label {
    pub text: BoundedString<16>,
}

#[derive(WorthAction)]
#[worth(name = "shop.file", writes(Desk, Ticket, Label))]
pub struct File {}

/// The hours of the tickets the reader sees.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "shop.hours", question = EntityRef<Ticket>, output = i64, reads(Ticket::DESK))]
pub struct Hours;

worth_program! {
    pub struct Shop;
    name: "shop",
    version: 1,
    entities: [Desk, Ticket, Label],
    actions: [File],
    recipes: [Hours],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Result<Home<Shop>, Error> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let key = worth_query_open::CursorKey::new([5; 32]);
    let config = HomeConfig::new(HomeId::from_bytes([5; 16]), clock, key);
    Ok(
        worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(disk), config)
            .bind_recipe::<Hours>(|reads, ticket| Ok(reads.row(*ticket)?.hours))
            .open()?
            .0,
    )
}

/// `name`, holding `abilities` on `scopes` and on `main`.
fn member(
    home: &Home<Shop>,
    name: &str,
    abilities: &[Ability],
    scopes: &[ScopeKey],
) -> Result<Session<Shop>, Error> {
    let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
    let grant = |label: String, rights: Rights, target| {
        let id = worth_query_host::grant_named(label.as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(id, who, rights, target)))
            .map(|_| ())
    };
    for scope in scopes {
        grant(
            format!("{name}@{}", scope.get()),
            Rights::of(abilities),
            GrantTarget::Scope(*scope),
        )?;
    }
    let mut on_main = vec![Ability::Enter, Ability::Commit];
    on_main.extend_from_slice(abilities);
    grant(
        format!("{name}@main"),
        Rights::of(&on_main),
        GrantTarget::Branch(MAIN),
    )?;
    home.session(who)
}

fn file<R>(
    clerk: &Session<Shop>,
    mut write: impl FnMut(&mut worth_query_host::Draft<'_, Shop, File>) -> Result<R, Error>,
) -> Result<R, Error> {
    let acted = clerk.act(Run::fresh(clerk.principal(), File {}), |draft, _| {
        write(draft)
    });
    Ok(acted.and_then(Acted::executed)?.0)
}

/// A producer host that holds a memo writer, never the home.
fn hours(
    writer: &MemoWriter<Shop>,
    pin: &PinnedSnapshot<Shop>,
    ticket: EntityRef<Ticket>,
) -> Result<i64, Error> {
    writer.save::<Hours>(pin, ticket)
}

#[test]
fn a_producer_host_persists_through_a_memo_writer_that_never_holds_the_home() -> Test {
    let disk = RamDisk::new();
    let home = open(&disk)?;
    let clerk = member(
        &home,
        "clerk",
        &[Ability::Read, Ability::Write],
        &[ScopeKey::named("east")],
    )?;
    let who = clerk.principal();
    let ticket = file(&clerk, |w| {
        w.in_scope(ScopeKey::named("east"));
        let desk = w.insert(Desk {
            name: BoundedString::new("front")?,
        })?;
        w.insert(Ticket { desk, hours: 3 })
    })?;
    let writer = OpsHome::new(&home).memo_writer();
    let pin = clerk.pin()?;
    let worker = writer.clone();
    let computed = std::thread::scope(|s| s.spawn(|| hours(&worker, &pin, ticket)).join());
    assert_eq!(computed.map_err(|_| "the producer host panicked")??, 3);
    drop((pin, clerk));
    home.close()?;
    drop(home);
    let home = open(&disk)?;
    let pin = home.session(who)?.pin()?;
    let stale = hours(&writer, &pin, ticket);
    assert!(stale.is_err(), "a dropped home's writer refuses");
    let sample = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .question_stats::<Hours>(&pin, Some(&ticket))
    };
    let before = sample()?;
    let warm = hours(&OpsHome::new(&home).memo_writer(), &pin, ticket)?;
    let ran = sample()?.since(before)?.settlement.executions;
    assert_eq!(
        (warm, ran),
        (3, 0),
        "the reopened home reuses the saved reading"
    );
    assert_eq!(answered(pin.with_job(|job| job.ask::<Hours>(&ticket))?), 3);
    Ok(())
}

#[test]
fn a_ticket_moving_into_sight_names_its_desk_only_once_visible() -> Test {
    let home = open(&RamDisk::new())?;
    let teller = member(
        &home,
        "teller",
        &[Ability::Read, Ability::Write],
        &[ScopeKey::named("east"), ScopeKey::named("west")],
    )?;
    let clerk = member(&home, "clerk", &[Ability::Read], &[ScopeKey::named("east")])?;
    let (desk, ticket, label) = file(&teller, |w| {
        w.in_scope(ScopeKey::named("west"));
        let desk = w.insert(Desk {
            name: BoundedString::new("back")?,
        })?;
        let ticket = w.insert(Ticket { desk, hours: 1 })?;
        w.in_scope(ScopeKey::named("east"));
        let label = w.insert(Label {
            text: BoundedString::new("rush")?,
        })?;
        Ok((desk, ticket, label))
    })?;
    let before = clerk.pin()?;
    file(&teller, |w| {
        w.move_scope(desk, ScopeKey::named("east"))?;
        w.set(label, Label::TEXT, BoundedString::new("calm")?)
    })?;
    let changes = clerk.pin()?.diff_from(&before)?;
    let of = |id| {
        (changes.iter())
            .find(|change| change.entity == id)
            .ok_or("a changed row is missing")
    };
    let cases = [
        (
            desk.id(),
            ChangeKind::Inserted,
            None,
            Some(ClassOwner::Root(desk.id())),
        ),
        (
            ticket.id(),
            ChangeKind::Inserted,
            None,
            Some(ClassOwner::OwnedBy(desk.id())),
        ),
    ];
    for (id, kind, before, after) in cases {
        let change = of(id)?;
        assert_eq!(
            (&change.kind, change.before_owner, change.after_owner),
            (&kind, before, after)
        );
    }
    let unclassed = Some(ClassOwner::Unclassed);
    assert_eq!(
        (of(label.id())?.before_owner, of(label.id())?.after_owner),
        (unclassed, unclassed)
    );
    Ok(())
}

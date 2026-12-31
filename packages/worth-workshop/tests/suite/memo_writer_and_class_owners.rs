//! A consumer built on the two facades alone: a producer host persists its
//! readings through a memo writer without holding the home, and a clerk
//! who reads one partition sees each changed ticket's desk exactly as that
//! side of the change discloses it.

use crate::suite::one_job::{answered, SaveOnce};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, Rights,
    ScopeKey, Timestamp, WorthEntity,
};
use worth_query_host::{
    Acted, ChangeKind, ClassOwner, Draft, Error, Grant, GrantTarget, Home, HomeId, PinnedSnapshot,
    Run, Session, SnapshotRead, MAIN,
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

#[worth_query_host::action(name = "shop.file_ticket", writes(Desk, Ticket))]
pub fn file_ticket(
    w: &mut Draft<'_, Shop, FileTicket>,
    scope: BoundedString<16>,
    desk_name: BoundedString<16>,
    hours: i64,
) -> Result<(EntityRef<Desk>, EntityRef<Ticket>), Error> {
    w.in_scope(ScopeKey::named(scope.as_str()));
    let desk = w.insert(Desk { name: desk_name })?;
    let ticket = w.insert(Ticket { desk, hours })?;
    Ok((desk, ticket))
}

#[worth_query_host::action(name = "shop.file_label", writes(Label))]
pub fn file_label(
    w: &mut Draft<'_, Shop, FileLabel>,
    scope: BoundedString<16>,
    text: BoundedString<16>,
) -> Result<EntityRef<Label>, Error> {
    w.in_scope(ScopeKey::named(scope.as_str()));
    w.insert(Label { text })
}

#[worth_query_host::action(name = "shop.move_and_relabel", writes(Desk, Label))]
pub fn move_and_relabel(
    w: &mut Draft<'_, Shop, MoveAndRelabel>,
    desk: EntityRef<Desk>,
    to_scope: BoundedString<16>,
    label: EntityRef<Label>,
    text: BoundedString<16>,
) -> Result<(), Error> {
    w.move_scope(desk, ScopeKey::named(to_scope.as_str()))?;
    w.set(label, Label::TEXT, text)
}

/// The hours of the tickets the reader sees.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "shop.hours", question = EntityRef<Ticket>, output = i64, reads(Ticket::DESK), memo = none)]
pub struct Hours;

worth_program! {
    pub struct Shop;
    name: "shop",
    version: 1,



    declare: [Desk, Ticket, Label, Hours, FileTicket, FileLabel, MoveAndRelabel],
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
    let (_, ticket) = clerk
        .act(Run::fresh(FileTicket {
            scope: BoundedString::new("east")?,
            desk_name: BoundedString::new("front")?,
            hours: 3,
        }))
        .and_then(Acted::executed)?
        .0;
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
    let (desk, ticket) = teller
        .act(Run::fresh(FileTicket {
            scope: BoundedString::new("west")?,
            desk_name: BoundedString::new("back")?,
            hours: 1,
        }))
        .and_then(Acted::executed)?
        .0;
    let label = teller
        .act(Run::fresh(FileLabel {
            scope: BoundedString::new("east")?,
            text: BoundedString::new("rush")?,
        }))
        .and_then(Acted::executed)?
        .0;
    let before = clerk.pin()?;
    teller
        .act(Run::fresh(MoveAndRelabel {
            desk,
            to_scope: BoundedString::new("east")?,
            label,
            text: BoundedString::new("calm")?,
        }))
        .and_then(Acted::executed)?;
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

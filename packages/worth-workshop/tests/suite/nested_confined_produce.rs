//! Assembly weight depends on incident occurrences, even before the
//! first insert. Their transforms affect only the settled positions.
use super::desk_world::Test;
use crate::suite::one_job::{answered, AskOnce, SaveOnce};
use std::sync::Arc;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, RebacPolicy, Rights, ScopeKey,
    Timestamp, WorthAction, WorthEntity, WorthProducer, WorthProjection, WorthRelation,
};
use worth_query_host::{
    Acted, Draft, Error, Grant, GrantTarget, Home, HomeId, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, OpenReport, RamDisk, RamMedia};
use worth_query_ops::OpsReadExt;

mod candidate_reads;

#[derive(WorthEntity)]
#[worth(name = "assembly.occurrence")]
pub struct Occurrence {
    pub weight: u64,
    pub transform: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="assembly.member",from=Occurrence,to=Occurrence)]
pub struct Member;

#[derive(WorthProjection)]
#[worth(of=Occurrence)]
struct Mass {
    weight: u64,
}

#[derive(WorthProjection)]
#[worth(of=Occurrence)]
struct Position {
    transform: u64,
}

#[derive(WorthAction)]
#[worth(name = "assembly.edit", writes(Occurrence, Member))]
pub struct Edit {}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="assembly.weight", question=Inspection, uses(Weight, Placed), output=u64, memo(Occurrence::WEIGHT), reads(Occurrence::WEIGHT), outgoing(Member))]
pub struct Weight;

type Part = EntityRef<Occurrence>;
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    worth_query_decl::WorthBinaryValue,
    worth_query_decl::WorthQuestion,
)]
#[worth(name = "assembly.inspection")]
#[repr(u8)]
pub enum Inspection {
    Total(Part) = 1,
    Members(Part) = 2,
    Placement(Part) = 3,
    Count(Part) = 4,
    Occupied(Part) = 5,
    Assembly(Part) = 6,
    Components(Part) = 7,
    Mass(Part) = 8,
    Transform(Part, Part) = 9,
}

fn weigh(
    c: &worth_query_host::Confined<'_, Assembly, Weight>,
    &question: &Inspection,
) -> Result<u64, worth_query_host::Demanded<worth_query_decl::NoRefusal>> {
    let ask = |q| c.ask::<Weight>(&q).map(answered);
    Ok(match question {
        Inspection::Total(owner) => ask(Inspection::Members(owner))?,
        Inspection::Members(owner) => {
            let ids = c.neighbor_ids_in::<Member>(owner, 10)?;
            let batch = c.neighbors_in_many::<Member, Mass>(&[owner], 10)?;
            assert_eq!(batch.for_source(owner), ids);
            assert!(c.neighbor_ids::<Member>(owner, 10)?.is_empty());
            ids.iter()
                .filter_map(|&id| batch.target(id))
                .map(|row| row.weight)
                .sum()
        }
        Inspection::Transform(owner, part) => {
            let batch = c.neighbors_in_many::<Member, Position>(&[owner], 10)?;
            batch.target(part).map_or(0, |row| row.transform)
        }
        Inspection::Placement(id) => c
            .output::<Placed>(id)?
            .ok_or_else(|| Error::not_found_entity(id.id()))?,
        Inspection::Mass(id) => c
            .field(id, Occurrence::WEIGHT)?
            .present()
            .ok_or_else(|| Error::not_found_entity(id.id()))?,
        Inspection::Count(owner) => ask(Inspection::Occupied(owner))?,
        Inspection::Occupied(owner) => {
            u64::from(!c.neighbor_ids_in::<Member>(owner, 1)?.is_empty())
        }
        Inspection::Assembly(owner) => {
            ask(Inspection::Placement(owner))? + ask(Inspection::Components(owner))?
        }
        Inspection::Components(owner) => {
            let batch = c.neighbors_in_many::<Member, Mass>(&[owner], 10)?;
            let mut total = 0;
            for &id in batch.for_source(owner) {
                total += batch
                    .target(id)
                    .ok_or_else(|| Error::not_found_entity(id.id()))?
                    .weight;
                total += ask(Inspection::Placement(id))?;
            }
            total
        }
    })
}

#[derive(WorthProducer)]
#[worth(name="assembly.position", subject = Occurrence, output=u64, reads(Occurrence::TRANSFORM))]
pub struct Placed;

worth_program! {
    pub struct Assembly;
    name:"assembly",
    entities:[Occurrence],
    relations:[Member],
    actions:[Edit],
    producers: [Placed], recipes: [Weight],
    naming:[candidate_reads::Names],
    authorization:BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(Member::RELATION.kind())
    ),
}

fn open(disk: &RamDisk) -> Test<Home<Assembly>> {
    Ok(open_with_report(disk)?.0)
}

fn open_with_report(disk: &RamDisk) -> Test<(Home<Assembly>, OpenReport)> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([3; 16]), clock, CursorKey::new([5; 32]));
    Ok(
        worth_query_open::HomeBuilder::<Assembly>::new(RamMedia::new(disk), config)
            .bind_recipe::<Weight>(weigh)
            .bind_producer::<Placed>(|r, id| Ok(2 * r.read_field(id, Occurrence::TRANSFORM)?))
            .open()?,
    )
}

fn editor(home: &Home<Assembly>) -> Test<Session<Assembly>> {
    let who = home.govern(|tx| tx.set_principal(b"builder", true))?.0;
    for (label, target, abilities) in [
        (
            "edit",
            GrantTarget::Scope(ScopeKey::DEFAULT),
            [Ability::Read, Ability::Write],
        ),
        (
            "main",
            GrantTarget::Branch(MAIN),
            [Ability::Enter, Ability::Commit],
        ),
    ] {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(label.as_bytes()),
                who,
                Rights::of(&abilities),
                target,
            ))
        })?;
    }
    Ok(home.session(who)?)
}

fn edit<T>(
    s: &Session<Assembly>,
    mut f: impl FnMut(&mut Draft<'_, Assembly, Edit>) -> Result<T, Error>,
) -> Test<T> {
    Ok(
        s.act(Run::fresh(s.principal(), Edit {}), |draft, _| f(draft))
            .and_then(Acted::executed)?
            .0,
    )
}

fn item(weight: u64) -> Occurrence {
    Occurrence {
        weight,
        transform: 3,
    }
}

#[test]
fn nested_totals_follow_only_membership_and_declared_fields() -> Test {
    let home = open(&RamDisk::new())?;
    let s = editor(&home)?;
    let (owner, a, b) = edit(&s, |w| {
        Ok((w.insert(item(0))?, w.insert(item(4))?, w.insert(item(7))?))
    })?;
    let read = || s.pin()?.once::<Weight>(Inspection::Total(owner));
    assert_eq!(read()?, 0);
    edit(&s, |w| w.relate::<Member>(a, owner))?;
    assert_eq!(read()?, 4);
    let misses = worth_query_ops::OpsHome::new(&home).memo_stats()?.misses;
    edit(&s, |w| w.set(a, Occurrence::TRANSFORM, 5))?;
    assert_eq!(read()?, 4);
    // Check the child directly too, so a parent hit cannot mask a miss.
    assert_eq!(s.pin()?.once::<Weight>(Inspection::Members(owner))?, 4);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).memo_stats()?.misses,
        misses
    );
    let denied = s.pin()?.once::<Weight>(Inspection::Transform(owner, a));
    assert!(matches!(denied, Err(ref e) if e.code() == "HOST_OUTSIDE_FOOTPRINT"));
    edit(&s, |w| w.set(a, Occurrence::WEIGHT, 6))?;
    assert_eq!(read()?, 6);
    edit(&s, |w| {
        w.unrelate::<Member>(a, owner)?;
        w.relate::<Member>(b, owner)
    })?;
    assert_eq!(read()?, 7);
    edit(&s, |w| w.unrelate::<Member>(b, owner))?;
    assert_eq!(read()?, 0);
    Ok(())
}

fn position(
    home: &Home<Assembly>,
    s: &Session<Assembly>,
    id: EntityRef<Occurrence>,
) -> Result<u64, Error> {
    home.save::<Weight>(&s.pin()?, Inspection::Placement(id))
}

#[test]
fn a_settled_output_moves_a_field_scoped_reading_across_reopen() -> Test {
    let disk = RamDisk::new();
    let home = open(&disk)?;
    let s = editor(&home)?;
    let who = s.principal();
    let id = edit(&s, |w| w.insert(item(5)))?;
    assert_eq!(position(&home, &s, id)?, 6);
    edit(&s, |w| w.set(id, Occurrence::TRANSFORM, 7))?;
    assert_eq!(position(&home, &s, id)?, 14);
    drop(s);
    home.close()?;
    drop(home);
    let home = open(&disk)?;
    let s = home.session(who)?;
    assert_eq!(position(&home, &s, id)?, 14);
    assert_eq!(worth_query_ops::OpsHome::new(&home).memo_stats()?.misses, 0);
    edit(&s, |w| w.set(id, Occurrence::TRANSFORM, 10))?;
    assert_eq!(position(&home, &s, id)?, 20);
    Ok(())
}

#[test]
fn a_durable_parent_rechecks_an_empty_child_range() -> Test {
    let disk = RamDisk::new();
    let home = open(&disk)?;
    let s = editor(&home)?;
    let who = s.principal();
    let (owner, child) = edit(&s, |w| Ok((w.insert(item(0))?, w.insert(item(3))?)))?;
    let count = |home: &Home<Assembly>, s: &Session<Assembly>| {
        home.save::<Weight>(&s.pin()?, Inspection::Count(owner))
    };
    assert_eq!(count(&home, &s)?, 0);
    drop(s);
    home.close()?;
    drop(home);
    let home = open(&disk)?;
    let s = home.session(who)?;
    assert_eq!(count(&home, &s)?, 0);
    assert_eq!(worth_query_ops::OpsHome::new(&home).memo_stats()?.misses, 0);
    edit(&s, |w| w.relate::<Member>(child, owner))?;
    assert_eq!(count(&home, &s)?, 1);
    Ok(())
}

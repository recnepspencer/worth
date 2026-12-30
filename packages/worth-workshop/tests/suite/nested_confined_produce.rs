//! Assembly weight depends on incident occurrences, even before the
//! first insert. Their transforms affect only the settled positions.
use super::desk_world::Test;
use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::sync::Arc;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthProducer,
    WorthProjection, WorthRelation, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, CursorKey, Draft, Error, Grant, GrantTarget, Home, HomeConfig, HomeId,
    ManualClock, OpenReport, RamDisk, RamMedia, Reading, Rights, Run, ScopeKey, Session, Timestamp,
    MAIN,
};

mod candidate_reads;

#[derive(WorthSchema)]
#[worth(entity = "assembly.occurrence")]
pub struct Occurrence {
    pub weight: u64,
    pub transform: u64,
}

#[derive(WorthSchema)]
#[worth(relation="assembly.member",from=Occurrence,to=Occurrence)]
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
#[worth(action = "assembly.edit", writes(Occurrence, Member))]
pub struct Edit {}

#[derive(WorthProducer)]
#[worth(producer="assembly.weight", evaluation=fresh, output=u64, memo(Occurrence::WEIGHT), reads(Occurrence::WEIGHT), outgoing(Member))]
pub struct Weight;

#[derive(WorthProducer)]
#[worth(producer="assembly.position", subject = Occurrence, output=u64, reads(Occurrence::TRANSFORM))]
pub struct Placed;

worth_program! {
    pub struct Assembly;
    name:"assembly",
    entities:[Occurrence],
    relations:[Member],
    actions:[Edit],
    producers:[Weight,Placed],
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
    Ok(Home::<Assembly>::builder(RamMedia::new(disk), config)
        .produce::<Placed>(|r, id| Ok(2 * r.field(id, Occurrence::TRANSFORM)?))
        .open()?)
}

fn editor(home: &Home<Assembly>) -> Test<Session<Assembly>> {
    let g = home.governance();
    let who = g.register_principal(b"builder")?;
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
        g.grant(&Grant::allow(
            g.grant_id(label.as_bytes()),
            who,
            Rights::of(&abilities),
            target,
        ))?;
    }
    Ok(home.session(who)?)
}

fn edit<T>(
    s: &Session<Assembly>,
    f: impl FnMut(&mut Draft<'_, Assembly, Edit>) -> Result<T, Error>,
) -> Test<T> {
    Ok(s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)?
        .0)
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
    let owners = [owner.id()];
    let range = Reading::for_relation_owners(Member::RELATION, &owners);
    let weigh = |c: &worth_query_host::Confined<'_, Assembly>, _: &worth_query_host::Work| {
        let ids = c.neighbors_in::<Member>(owner, 10)?;
        let batch = c.neighbors_in_many::<Member, Mass>(&[owner], 10)?;
        assert_eq!(batch.for_source(owner), ids);
        assert!(c.neighbors::<Member>(owner, 10)?.is_empty());
        Ok(ids
            .iter()
            .filter_map(|&id| batch.target(id))
            .map(|row| row.weight)
            .sum())
    };
    let read = || {
        s.pin()?
            .ask_once::<Weight>(Reading::for_rows(b"total", &[]), |p, _| {
                p.produce::<Weight>(range, weigh)
            })
    };
    assert_eq!(read()?, 0);
    edit(&s, |w| w.relate::<Member>(a, owner))?;
    assert_eq!(read()?, 4);
    let misses = home.memo_stats()?.misses;
    edit(&s, |w| w.set(a, Occurrence::TRANSFORM, 5))?;
    assert_eq!(read()?, 4);
    // Check the child directly too, so a parent hit cannot mask a miss.
    assert_eq!(s.pin()?.ask_once::<Weight>(range, weigh)?, 4);
    assert_eq!(home.memo_stats()?.misses, misses);
    let denied = s
        .pin()?
        .ask_once::<Weight>(range.inputs(b"position"), |c, _| {
            let batch = c.neighbors_in_many::<Member, Position>(&[owner], 10)?;
            Ok(batch.target(a).map_or(0, |row| row.transform))
        });
    assert!(matches!(denied, Err(Error::OutsideFootprint { .. })));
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
    home.save::<Weight>(
        &s.pin()?,
        Reading::for_rows(b"position", &[id.id()]),
        |c, _| {
            Ok(c.produced::<Placed, _>(id)?
                .ok_or(Error::NotFound(id.id()))?)
        },
    )
}

#[test]
fn a_settled_output_moves_a_field_scoped_reading_across_reopen() -> Test {
    let disk = RamDisk::new();
    let home = open(&disk)?;
    let s = editor(&home)?;
    let who = s.principal();
    let id = edit(&s, |w| w.insert(item(5)))?;
    let denied = s
        .pin()?
        .ask_once::<Weight>(Reading::for_rows(b"outside", &[]), |c, _| {
            Ok(c.produced::<Placed, _>(id)?.unwrap_or_default())
        });
    assert!(matches!(denied, Err(Error::OutsideFootprint { .. })));
    assert_eq!(position(&home, &s, id)?, 6);
    edit(&s, |w| w.set(id, Occurrence::TRANSFORM, 7))?;
    assert_eq!(position(&home, &s, id)?, 14);
    drop(s);
    home.close()?;
    drop(home);
    let home = open(&disk)?;
    let s = home.session(who)?;
    assert_eq!(position(&home, &s, id)?, 14);
    assert_eq!(home.memo_stats()?.misses, 0);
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
        home.save::<Weight>(&s.pin()?, Reading::for_rows(b"count", &[]), |p, _| {
            let owners = [owner.id()];
            p.produce::<Weight>(
                Reading::for_relation_owners(Member::RELATION, &owners),
                |c, _| Ok(u64::from(!c.neighbors_in::<Member>(owner, 1)?.is_empty())),
            )
        })
    };
    assert_eq!(count(&home, &s)?, 0);
    drop(s);
    home.close()?;
    drop(home);
    let home = open(&disk)?;
    let s = home.session(who)?;
    assert_eq!(count(&home, &s)?, 0);
    assert_eq!(home.memo_stats()?.misses, 0);
    edit(&s, |w| w.relate::<Member>(child, owner))?;
    assert_eq!(count(&home, &s)?, 1);
    Ok(())
}

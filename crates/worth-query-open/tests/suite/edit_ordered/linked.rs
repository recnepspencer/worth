//! The edges and rows seen by an ordered edit belong to one attempt.
use super::super::fixture::{clock, principal, EDITOR, HOME};
use std::collections::BTreeSet;
use worth_query_decl::{
    worth_program, BranchAuthorization, IndexProbe, RebacPolicy, SpatialBox, Value, WorthAction,
    WorthEntity, WorthManagedIndex, WorthMultikeyIndex,
};
use worth_query_host::{Acted, Error, Home, Run};
use worth_query_open::{CursorKey, ExecutionRequestPolicy, HomeConfig, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "records.book")]
pub struct Book {
    pub label: i64,
}

#[derive(WorthEntity)]
#[worth(name = "records.entry",owned_by=Book,key=number)]
pub struct Entry {
    pub number: i64,
    pub end: i64,
    pub active: bool,
    pub area: SpatialBox<2>,
    pub tags: BTreeSet<i64>,
    #[worth(sensitive)]
    pub note: i64,
}

fn entry(number: i64) -> Entry {
    Entry {
        number,
        note: 19,
        active: true,
        end: number + 2,
        area: area(i32::try_from(number).unwrap()),
        tags: BTreeSet::from([number, number + 10]),
    }
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "records.link", from = Entry, to = Entry, on_delete = detach, cross_context)]
pub struct Link;

#[derive(WorthAction)]
#[worth(name = "records.change", writes(Book, Entry, Link))]
pub struct Change {}

fn area(at: i32) -> SpatialBox<2> {
    SpatialBox::new([f64::from(at), 0.0], [f64::from(at) + 0.4, 1.0]).unwrap()
}

#[derive(WorthMultikeyIndex)]
#[worth(name = "records.area", on = Entry, spatial(area))]
pub struct ByArea;
#[derive(WorthMultikeyIndex)]
#[worth(name = "records.tags", on = Entry, each(tags))]
pub struct ByTag;
#[derive(WorthManagedIndex)]
#[worth(name = "records.span", on = Entry, interval(number,end))]
pub struct BySpan;

worth_program! {
    pub struct Records;
    name: "records",
    entities: [Book,Entry],
    relations: [Link],
    indexes: [ByArea,ByTag,BySpan],
    actions: [Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Records> {
    worth_query_open::HomeBuilder::new(RamMedia::new(disk), config())
        .open()
        .unwrap()
        .0
}

fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
        .birth_key(crate::suite::fixture::paired_key())
        .workers(ExecutionRequestPolicy::Automatic(2.try_into().unwrap()))
}

#[test]
fn adjacency_sees_own_writes_in_both_directions_and_marks_omissions() {
    let home = open(&RamDisk::new());
    let actor = principal(&home, "writer", EDITOR);
    let editor = home.session(actor).unwrap();
    editor
        .act(Run::fresh(actor, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            let root = d.insert_owned(book, entry(0))?;
            let leaf = d.insert_owned(book, entry(1))?;
            d.relate::<Link>(root, leaf)?;
            d.edit_ordered(
                &[false, true],
                |view, &read| {
                    let out = view.neighbors::<Link>(root, 1)?;
                    assert!(!out.truncated());
                    assert!(view.neighbors::<Link>(root, 0)?.truncated());
                    assert!(view.neighbors::<Link>(leaf, 0)?.steps().is_empty());
                    assert_eq!(view.neighbors_in::<Link>(leaf, 1)?.steps()[0].1.id()?, root);
                    Ok::<_, Error>((read, out.steps()[0].1.view()?.number))
                },
                |stage, (read, n)| {
                    if read {
                        assert_eq!(n, 7);
                    } else {
                        stage.set(leaf, Entry::NUMBER, 7)?;
                    }
                    Ok(())
                },
            )?;
            d.delete(leaf)?;
            d.edit_ordered(
                &[()],
                |view, _| Ok(view.neighbors::<Link>(root, 0)?.truncated()),
                |_, omitted| {
                    assert!(!omitted);
                    Ok::<_, Error>(())
                },
            )
        })
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn predicates_use_prefix_membership_and_disclose_only_visible_hits() {
    use super::super::fixture::{grant, EDITED_ELSEWHERE};
    use worth_query_decl::Ability;
    use worth_query_decl::Disclosed;
    use worth_query_host::GrantTarget;
    let home = open(&RamDisk::new());
    let actor = principal(&home, "writer", EDITOR);
    let writer = home.session(actor).unwrap();
    let hidden = EDITED_ELSEWHERE[0];
    grant(&home, ("other", actor), EDITOR, GrantTarget::Scope(hidden));
    let ((id, book), _) = writer
        .act(Run::fresh(actor, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            let id = d.insert_owned(book, entry(2))?;
            let other = d.in_scope(hidden).insert(Book { label: 2 })?;
            d.insert_owned(other, entry(2))?;
            Ok((id, book))
        })
        .and_then(Acted::executed)
        .unwrap();
    let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    home.session(reader)
        .unwrap()
        .act(Run::fresh(reader, Change {}), |d, _| {
            let added = d.insert_owned(book, entry(3))?;
            d.set(added, Entry::AREA, area(2))?;
            d.set(id, Entry::END, 9)?;
            d.edit_ordered(
                &[()],
                |v, _| {
                    let hits = v.probe::<ByArea>(&IndexProbe::overlapping(area(2))?)?;
                    assert_eq!(hits.len(), 2);
                    assert_eq!(
                        hits.iter()
                            .find(|r| r.entity() == id.id())
                            .unwrap()
                            .value(Entry::NOTE)?,
                        Disclosed::Withheld
                    );
                    assert_eq!(
                        v.probe::<BySpan>(&IndexProbe::Stab(Value::Int(8)))?[0].id()?,
                        id
                    );
                    assert_eq!(
                        v.probe::<ByTag>(&IndexProbe::Exact(Value::Int(3)))?[0].id()?,
                        added
                    );
                    assert_eq!(
                        v.probe::<ByTag>(&IndexProbe::All(vec![Value::Int(2), Value::Int(12)]))?
                            .len(),
                        1
                    );
                    assert_eq!(
                        v.probe::<ByTag>(&IndexProbe::Any(vec![Value::Int(13), Value::Int(12)]))?
                            .len(),
                        2
                    );
                    assert_eq!(
                        v.probe::<ByTag>(&IndexProbe::Range(Value::Int(2), Value::Int(3)))?
                            .len(),
                        2
                    );
                    assert!(matches!(
                        v.probe::<ByArea>(&IndexProbe::Exact(Value::Int(0))),
                        Err(ref e) if e.code() == "HOST_UNSUPPORTED"));
                    Ok::<_, Error>(())
                },
                |_, ()| Ok(()),
            )
        })
        .and_then(Acted::executed)
        .unwrap();
}

mod invariants;
mod neighbors;
mod operands;
mod postings;
mod rule;
mod scale;
mod selections;
mod settlement;

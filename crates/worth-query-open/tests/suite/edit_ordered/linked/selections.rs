use super::super::super::fixture::{grant, EDITED_ELSEWHERE};
use super::*;
use worth_query_decl::Ability;
use worth_query_host::GrantTarget;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

#[derive(WorthManagedIndex)]
#[worth(name = "records.private_span", on = Entry, interval(number, note))]
pub struct PrivateSpan;

worth_program! {
    pub struct PrivateRecords;
    name: "records.private",
    entities: [Book, Entry],
    relations: [Link],
    indexes: [PrivateSpan],
    actions: [Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_interval_with_one_sensitive_endpoint_requires_sensitive_read_access() {
    let (home, _) = worth_query_open::HomeBuilder::<PrivateRecords>::new(
        RamMedia::new(&RamDisk::new()),
        config(),
    )
    .open()
    .unwrap();
    let author = principal(&home, "author", EDITOR);
    let writer = home.session(author).unwrap();
    let (row, _) = writer
        .act(Run::fresh(author, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            d.insert_owned(book, entry(3))
        })
        .and_then(Acted::executed)
        .unwrap();
    let query = IndexProbe::Stab(Value::Int(7));
    let hits = writer.pin().unwrap().probe::<PrivateSpan>(&query).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id().unwrap(), row);
    let reader = home
        .session(principal(&home, "reader", &[Ability::Read]))
        .unwrap();
    assert!(reader
        .pin()
        .unwrap()
        .probe::<PrivateSpan>(&query)
        .unwrap()
        .is_empty());
}

#[test]
fn hidden_selection_changes_are_indistinguishable_from_unrelated_writes() {
    for matched in [false, true] {
        for change in ["insert", "update", "delete"] {
            let home = open(&RamDisk::new());
            let author = principal(&home, "author", EDITOR);
            let scope = EDITED_ELSEWHERE[0];
            grant(
                &home,
                ("private", author),
                EDITOR,
                GrantTarget::Scope(scope),
            );
            let writer = home.session(author).unwrap();
            let ((book, private, existing), _) = writer
                .act(Run::fresh(author, Change {}), |d, _| {
                    let book = d.insert(Book { label: 1 })?;
                    let private = d.in_scope(scope).insert(Book { label: 2 })?;
                    let existing = if change == "insert" {
                        None
                    } else {
                        Some(d.insert_owned(private, entry(if matched { 3 } else { 8 }))?)
                    };
                    Ok((book, private, existing))
                })
                .and_then(Acted::executed)
                .unwrap();
            let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
            let mut attempts = 0;
            let (_, commit) = home
                .session(reader)
                .unwrap()
                .act(Run::fresh(reader, Change {}), |d, _| {
                    d.edit_ordered(
                        &[()],
                        |v, _| {
                            let k = Value::Int(3);
                            for q in [
                                IndexProbe::Exact(k.clone()),
                                IndexProbe::All(vec![k.clone()]),
                                IndexProbe::Any(vec![k.clone()]),
                                IndexProbe::Range(k.clone(), Value::Int(4)),
                            ] {
                                assert!(v.probe::<ByTag>(&q)?.is_empty());
                            }
                            assert!(v.probe::<BySpan>(&IndexProbe::Stab(k))?.is_empty());
                            assert!(v
                                .probe::<ByArea>(&IndexProbe::overlapping(area(3)).unwrap())?
                                .is_empty());
                            Ok::<_, Error>(())
                        },
                        |_, ()| Ok(()),
                    )?;
                    attempts += 1;
                    if attempts == 1 {
                        writer
                            .act(Run::fresh(author, Change {}), |w, _| {
                                match existing {
                                    None => {
                                        w.in_scope(scope).insert_owned(
                                            private,
                                            entry(if matched { 3 } else { 8 }),
                                        )?;
                                    }
                                    Some(id) if change == "delete" => w.delete(id)?,
                                    Some(id) => {
                                        w.set(id, Entry::TAGS, BTreeSet::from([99]))?;
                                        w.set(id, Entry::AREA, area(12))?;
                                    }
                                }
                                Ok(())
                            })?
                            .executed()?;
                    }
                    d.set(book, Book::LABEL, 7)
                })
                .and_then(Acted::executed)
                .unwrap();
            assert_eq!((attempts, commit.attempts()), (1, 1), "{matched} {change}");
        }
    }
}

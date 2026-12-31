use super::super::super::fixture::{grant, EDITED_ELSEWHERE};
use super::*;
use worth_query_decl::Ability;
use worth_query_host::GrantTarget;
use worth_query_ops::OpsCommittedExt;

#[derive(WorthIndex)]
#[worth(name = "records.private_span", on = Entry, interval(number, note))]
pub struct PrivateSpan;

worth_program! {
    pub struct PrivateRecords;
    name: "records.private",



    declare: [PrivateSpan, Book, Entry, Change, Link],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[worth_query_host::action(
    name = "records.hidden_selection_step",
    writes(Book),
    reads(Entry),
    probes(ByTag, BySpan, ByArea),
    with = RecordsHooks
)]
pub fn hidden_selection_step(
    d: &mut Draft<'_, Records, HiddenSelectionStep>,
    hooks: &RecordsHooks,
    book: EntityRef<Book>,
    private: EntityRef<Book>,
    scope: ScopeKey,
    existing: Option<EntityRef<Entry>>,
    matched: bool,
    delete: bool,
) -> Result<(), Error> {
    d.edit_ordered(
        &[()],
        |v, _| {
            for q in [
                worth_query_host::SetProbe::Exact(3),
                worth_query_host::SetProbe::All(vec![3]),
                worth_query_host::SetProbe::Any(vec![3]),
                worth_query_host::SetProbe::Range(3, 4),
            ] {
                assert!(v.probe::<ByTag>(q)?.is_empty());
            }
            assert!(v.probe::<BySpan>(3)?.is_empty());
            assert!(v.probe::<ByArea>(area(3))?.is_empty());
            Ok::<_, Error>(())
        },
        |_, ()| Ok(()),
    )?;
    let mut attempts = hooks.attempts.lock().unwrap();
    *attempts += 1;
    let first = *attempts == 1;
    drop(attempts);
    if first {
        let writer = hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.actor.get().unwrap())?;
        let ops = match existing {
            None => vec![
                RecordOp::InScope { scope },
                entry_op(private, entry(if matched { 3 } else { 8 })),
            ],
            Some(id) if delete => vec![RecordOp::DeleteEntry { entry: id }],
            Some(id) => vec![
                RecordOp::SetEntryTags {
                    entry: id,
                    tags: BTreeSet::from([99]),
                },
                RecordOp::SetEntryArea {
                    entry: id,
                    area: area(12),
                },
            ],
        };
        writer.act(Run::fresh(Change::ops(ops)))?.executed()?;
    }
    d.set(book, Book::LABEL, 7)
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
    let (seeded, _) = writer
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(3)),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let row = seeded.entries[0];
    let query = 7;
    let hits = writer.pin().unwrap().probe::<PrivateSpan>(query).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id().unwrap(), row);
    let reader = home
        .session(principal(&home, "reader", &[Ability::Read]))
        .unwrap();
    assert!(reader
        .pin()
        .unwrap()
        .probe::<PrivateSpan>(query)
        .unwrap()
        .is_empty());
}

#[test]
fn hidden_selection_changes_are_indistinguishable_from_unrelated_writes() {
    for matched in [false, true] {
        for change in ["insert", "update", "delete"] {
            let hooks = RecordsHooks::default();
            let home = open_with_hooks(&RamDisk::new(), hooks.clone()).0;
            let author = principal(&home, "author", EDITOR);
            let _ = hooks.actor.set(author);
            let scope = EDITED_ELSEWHERE[0];
            grant(
                &home,
                ("private", author),
                EDITOR,
                GrantTarget::Scope(scope),
            );
            let writer = home.session(author).unwrap();
            let mut ops = vec![
                RecordOp::InsertBook { label: 1 },
                RecordOp::InScope { scope },
                RecordOp::InsertBook { label: 2 },
            ];
            if change != "insert" {
                ops.push(entry_on_last_op(entry(if matched { 3 } else { 8 })));
            }
            let (seeded, _) = writer
                .act(Run::fresh(Change::ops(ops)))
                .and_then(Acted::executed)
                .unwrap();
            let (book, private) = (seeded.books[0], seeded.books[1]);
            let existing = seeded.entries.first().copied();
            let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
            let (_, commit) = home
                .session(reader)
                .unwrap()
                .act(Run::fresh(HiddenSelectionStep {
                    book,
                    private,
                    scope,
                    existing,
                    matched,
                    delete: change == "delete",
                }))
                .and_then(Acted::executed)
                .unwrap();
            let attempts = *hooks.attempts.lock().unwrap();
            assert_eq!((attempts, commit.attempts()), (1, 1), "{matched} {change}");
        }
    }
}

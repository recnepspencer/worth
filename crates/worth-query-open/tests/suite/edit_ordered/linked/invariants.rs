//! A changed-row decision must see the very prefix the editor accepted.
use super::super::super::fixture::{grant, EDITED_ELSEWHERE};
use super::*;
use std::sync::{Arc, Mutex, OnceLock};
use worth_query_decl::lowering::{
    ChangedKey, Follow, RuleDecl, WorthBoundInvariant, WorthInvariant, WorthRule,
};
use worth_query_decl::{Scope, ScopeRows, Violation};
use worth_query_host::GrantTarget;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

mod merges;

/// A linked entry can only be retired if another entry covers its old box.
pub struct Coverage;
impl ::worth_query_decl::__macro::WorthDeclaration for Coverage {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for Coverage {
    const NAME: &'static str = "records.retirement";
    type Entity = Entry;
    fn prepare_scope(_: ChangedKey<'_, Entry>) -> Scope<Entry> {
        Scope::changed()
    }

    fn check(_: &Scope<Entry>, rows: ScopeRows<'_, Entry>) -> Result<(), Violation> {
        for row in rows.iter().filter(|r| !r.exists()) {
            let prior = row
                .before()?
                .ok_or_else(|| Violation::new("missing prior"))?;
            if !rows.sources_before::<Link>(row.id())?.is_empty() {
                let old = prior.get(Entry::AREA)?;
                let hits = rows.probe::<ByArea>(old)?;
                if hits.is_empty() || hits.iter().any(|(id, _)| *id == row.id()) {
                    return Err(Violation::new("missing replacement"));
                }
            }
        }
        Ok(())
    }
}

pub struct Inspect;
impl WorthBoundInvariant for Inspect {
    const NAME: &'static str = "records.inspect";
    type Entity = Entry;
    const FOLLOWS: &'static [Follow<Entry>] =
        &[worth_query_decl::FollowPath::targets::<Link>().follow()];
    fn prepare_scope(_: ChangedKey<'_, Entry>) -> Scope<Entry> {
        Scope::changed()
    }
}
impl ::worth_query_decl::__macro::WorthDeclaration for Inspect {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Inspect {
    const RULE: RuleDecl = RuleDecl::bound_invariant::<Inspect>();
}

#[derive(Clone, Default)]
pub struct CheckedHooks {
    pub home: Arc<OnceLock<Home<Checked>>>,
    pub writer: Arc<OnceLock<worth_query_decl::EntityId>>,
    pub observed: Arc<Mutex<Vec<(usize, bool, bool, u64)>>>,
    pub attempts: Arc<Mutex<usize>>,
}

#[worth_query_host::action(name = "checked.replace_leaf_ordered", writes(Entry))]
pub fn replace_leaf_ordered(
    d: &mut Draft<'_, Checked, ReplaceLeafOrdered>,
    book: EntityRef<Book>,
    leaf: EntityRef<Entry>,
) -> Result<(), Error> {
    d.edit_ordered(
        &[()],
        |_, _| Ok::<_, Error>(()),
        |stage, ()| {
            stage.delete(leaf)?;
            let new = stage.insert_owned(book, entry(5))?;
            stage.set(new, Entry::AREA, area(7))?;
            stage.set(new, Entry::END, 20)
        },
    )
}

#[worth_query_host::action(
    name = "checked.twins_ordered",
    reads(Link),
    writes(Entry),
    probes(ByArea, BySpan),
    with = CheckedHooks
)]
pub fn twins_ordered(
    d: &mut Draft<'_, Checked, TwinsOrdered>,
    hooks: &CheckedHooks,
    id: EntityRef<Entry>,
    racing: Option<EntityRef<Entry>>,
) -> Result<(), Error> {
    let observed = Arc::clone(&hooks.observed);
    d.edit_ordered(
        &[()],
        |v, _| {
            let q = area(7);
            let hits = v.probe::<ByArea>(q)?;
            let walk = v.neighbors::<Link>(id, 0)?;
            let refused = v.probe::<BySpan>(7)?.is_empty();
            Ok::<_, Error>((
                hits.len(),
                walk.truncated(),
                refused,
                v.work().ledger().work_units(),
            ))
        },
        |stage, result| {
            observed.lock().unwrap().push(result);
            stage.set(id, Entry::END, 40)
        },
    )?;
    // Removing an unrelated hidden hit must not reveal its
    // former membership through an extra writer retry.
    if let Some(racing) = racing
        && hooks.observed.lock().unwrap().len() == 1
    {
        hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.writer.get().unwrap())?
            .act(Run::fresh(Change::ops([RecordOp::DeleteEntry {
                entry: racing,
            }])))?
            .executed()?;
    }
    Ok(())
}

#[worth_query_host::action(
    name = "checked.phantom_ordered",
    writes(Entry),
    with = CheckedHooks
)]
pub fn phantom_ordered(
    d: &mut Draft<'_, Checked, PhantomOrdered>,
    hooks: &CheckedHooks,
    id: EntityRef<Entry>,
    other: EntityRef<Book>,
) -> Result<(), Error> {
    let mut attempts = hooks.attempts.lock().unwrap();
    *attempts += 1;
    let first = *attempts == 1;
    drop(attempts);
    d.set(id, Entry::END, 40)?;
    if first {
        hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.writer.get().unwrap())?
            .act(Run::fresh(Change::ops([entry_op(other, entry(7))])))?
            .executed()?;
    }
    Ok(())
}

worth_program! {
    pub struct Checked;
    name: "checked",
    resources: [CheckedHooks],
    declare: [
        Coverage,
        Inspect,
        ByArea,
        ByTag,
        BySpan,
        Book,
        Entry,
        Change,
        ReplaceLeafOrdered,
        TwinsOrdered,
        PhantomOrdered,
        Link,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn checked(
    disk: &RamDisk,
    inspect: impl Fn(ScopeRows<'_, Entry>) -> Result<(), Violation> + Send + Sync + 'static,
) -> Home<Checked> {
    worth_query_open::HomeBuilder::<Checked>::new(RamMedia::new(disk), config())
        .provide(CheckedHooks::default())
        .bind_invariant::<Inspect>(move |_, rows| inspect(rows))
        .open()
        .unwrap()
        .0
}

fn checked_with_hooks(
    disk: &RamDisk,
    hooks: CheckedHooks,
    inspect: impl Fn(ScopeRows<'_, Entry>) -> Result<(), Violation> + Send + Sync + 'static,
) -> Home<Checked> {
    let home = worth_query_open::HomeBuilder::<Checked>::new(RamMedia::new(disk), config())
        .provide(hooks.clone())
        .bind_invariant::<Inspect>(move |_, rows| inspect(rows))
        .open()
        .unwrap()
        .0;
    let _ = hooks.home.set(home.clone());
    home
}

#[test]
fn deletion_only_checks_require_a_surviving_replacement_and_recover_prior_links() {
    let disk = RamDisk::new();
    let home = checked(&disk, |_| Ok(()));
    let who = principal(&home, "author", EDITOR);
    let editor = home.session(who).unwrap();
    let (seeded, _) = editor
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(1)),
            entry_on_last_op(entry(7)),
            RecordOp::RelateEntriesByIdx {
                from_idx: 0,
                to_idx: 1,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (book, leaf) = (seeded.books[0], seeded.entries[1]);
    let refused = editor
        .act(Run::fresh(Change::ops([RecordOp::DeleteEntry {
            entry: leaf,
        }])))
        .and_then(Acted::executed);
    assert!(matches!(
        refused,
        Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("records.retirement")
    ));
    assert!(editor.pin().unwrap().exists(leaf).unwrap());
    drop(editor);
    drop(home);

    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let home = checked(&disk, move |rows| {
        let old = rows.iter().find(|row| row.id() == leaf).unwrap();
        assert!(!old.exists());
        assert!(old.decode().is_err());
        assert_eq!(old.before()?.unwrap().get(Entry::NUMBER)?, 7);
        let added = rows
            .iter()
            .find(|row| row.exists() && row.get(Entry::NUMBER) == Ok(5))
            .unwrap();
        assert!(added.before()?.is_none());
        let region = area(7);
        let hits = rows.probe_owned::<ByArea>(book, region)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, added.id());
        assert_eq!(hits[0].1.end, 20);
        assert_eq!(
            rows.probe::<ByTag>(worth_query_host::SetProbe::Exact(7))?
                .len(),
            0
        );
        assert_eq!(
            rows.probe::<ByTag>(worth_query_host::SetProbe::Range(4, 8))?
                .len(),
            1
        );
        assert_eq!(rows.probe::<BySpan>(19)?[0].0, added.id());
        log.lock().unwrap().push(rows.lookup_work()?);
        Ok(())
    });
    home.session(who)
        .unwrap()
        .act(Run::fresh(ReplaceLeafOrdered { book, leaf }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), [7]);
}

#[test]
fn swallowing_an_unsupported_predicate_cannot_authorize_the_attempt() {
    let home = checked(&RamDisk::new(), |rows| {
        assert!(matches!(
            rows.probe::<super::neighbors::Position>(worth_query_host::OrderedProbe::pred((
                true, 4, 0
            ))),
            Err(worth_query_decl::Error::InvalidDeclaration { .. })
        ));
        Ok(())
    });
    let who = principal(&home, "writer", EDITOR);
    let result = home
        .session(who)
        .unwrap()
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(2)),
        ])))
        .and_then(Acted::executed);
    assert!(matches!(
        result,
        Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("records.inspect")
    ));
}

#[test]
fn hidden_membership_cannot_change_answers_charges_or_refusals() {
    twins(false);
}

#[test]
fn removing_a_hidden_hit_cannot_force_a_writer_retry() {
    twins(true);
}

fn twins(race: bool) {
    for hidden in [false, true] {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let hooks = CheckedHooks::default();
        let home = checked_with_hooks(&RamDisk::new(), hooks.clone(), move |rows| {
            for row in rows.iter().filter(|r| r.get(Entry::END) == Ok(40)) {
                let q = area(7);
                let hits = rows.probe::<ByArea>(q)?;
                let prior = rows.targets_before::<Link>(row.id())?;
                let reached = row.reached(worth_query_decl::FollowPath::targets::<Link>())?;
                log.lock().unwrap().push((
                    hits.len(),
                    prior.len(),
                    reached.len(),
                    rows.lookup_work()?,
                ));
                if !hits.is_empty() || !prior.is_empty() || !reached.is_empty() {
                    return Err(Violation::new("occupied"));
                }
            }
            Ok(())
        });
        let writer = principal(&home, "writer", EDITOR);
        let _ = hooks.writer.set(writer);
        let reader = principal(&home, "reader", EDITOR);
        let scope = EDITED_ELSEWHERE[0];
        grant(&home, ("other", writer), EDITOR, GrantTarget::Scope(scope));
        let mut ops = vec![
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(1)),
            RecordOp::InScope { scope },
            RecordOp::InsertBook { label: 2 },
        ];
        if hidden {
            ops.push(entry_on_last_op(entry(7)));
            ops.push(RecordOp::RelateEntriesByIdx {
                from_idx: 0,
                to_idx: 1,
            });
        }
        if race {
            let mut extra = entry(12);
            if hidden {
                extra.area = area(7);
            }
            ops.push(entry_on_last_op(extra));
        }
        let (seeded, _) = home
            .session(writer)
            .unwrap()
            .act(Run::fresh(Change::ops(ops)))
            .and_then(Acted::executed)
            .unwrap();
        let id = seeded.entries[0];
        let racing = if race {
            seeded.entries.last().copied()
        } else {
            None
        };
        let (_, receipt) = home
            .session(reader)
            .unwrap()
            .act(Run::fresh(TwinsOrdered { id, racing }))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(receipt.attempts(), 1);
        assert_eq!(*hooks.observed.lock().unwrap(), [(0, false, true, 3)]);
        assert_eq!(*seen.lock().unwrap(), [(0, 0, 0, 2)]);
    }
}

#[test]
fn an_invariant_visits_only_the_changed_record_and_exact_old_and_new_hits() {
    for n in [50, 500, 5_000] {
        let disk = RamDisk::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let open = || {
            let log = Arc::clone(&seen);
            checked(&disk, move |rows| {
                for row in rows.iter() {
                    let Some(before) = row.before()? else {
                        continue;
                    };
                    let mut neighbors = Vec::new();
                    for region in [before.get(Entry::AREA)?, row.get(Entry::AREA)?] {
                        for (id, hit) in rows.probe::<ByArea>(region)? {
                            if id != row.id() {
                                neighbors.push(hit.number);
                            }
                        }
                    }
                    log.lock()
                        .unwrap()
                        .push((rows.len(), neighbors, rows.lookup_work()?));
                }
                Ok(())
            })
        };
        let mut home = open();
        let who = principal(&home, "author", EDITOR);
        let mut ops = vec![RecordOp::InsertBook { label: 1 }];
        for i in 1..n {
            ops.push(entry_on_last_op(entry(4 * i)));
        }
        let mut moving = entry(0);
        moving.area = area(4);
        ops.push(entry_on_last_op(moving));
        let (seeded, _) = home
            .session(who)
            .unwrap()
            .act(Run::fresh(Change::ops(ops)))
            .and_then(Acted::executed)
            .unwrap();
        let id = *seeded.entries.last().unwrap();
        for (cold, to, expected) in [(false, 8, vec![4, 8]), (true, 4, vec![8, 4])] {
            if cold {
                worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
                drop(home);
                home = open();
            }
            home.session(who)
                .unwrap()
                .act(Run::fresh(Change::ops([RecordOp::SetEntryArea {
                    entry: id,
                    area: area(to),
                }])))
                .and_then(Acted::executed)
                .unwrap();
            let observed = std::mem::take(&mut *seen.lock().unwrap());
            assert_eq!(observed, [(1, expected, 5)], "n={n} cold={cold}");
        }
    }
}

#[test]
fn a_phantom_between_open_and_seal_retries_the_invariant_on_the_winning_head() {
    let answers = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&answers);
    let hooks = CheckedHooks::default();
    let home = checked_with_hooks(&RamDisk::new(), hooks.clone(), move |rows| {
        if rows.iter().any(|r| r.get(Entry::END) == Ok(40)) {
            let hits = rows.probe::<ByArea>(area(7))?;
            log.lock().unwrap().push((hits.len(), rows.lookup_work()?));
            if !hits.is_empty() {
                return Err(Violation::new("occupied"));
            }
        }
        Ok(())
    });
    let who = principal(&home, "author", EDITOR);
    let _ = hooks.writer.set(who);
    let editor = home.session(who).unwrap();
    let (seeded, _) = editor
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(1)),
            RecordOp::InsertBook { label: 2 },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (id, other) = (seeded.entries[0], seeded.books[1]);
    let result = editor
        .act(Run::fresh(PhantomOrdered { id, other }))
        .and_then(Acted::executed);
    assert!(matches!(
        result,
        Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("records.inspect")
    ));
    assert_eq!(*hooks.attempts.lock().unwrap(), 2);
    assert_eq!(*answers.lock().unwrap(), [(0, 1), (1, 2)]);
    assert_eq!(editor.pin().unwrap().view(id).unwrap().end, 3);
}

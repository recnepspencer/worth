use super::*;
use worth_query_decl::lowering::{BranchGateDecl, BranchPolicyDecl, WorthBranchPolicy, WorthGate};
use worth_query_decl::{Landing, Scope, ScopeRows, Violation, WorthBranch};
use worth_query_host::SnapshotRead;

#[derive(WorthIndex)]
#[worth(name = "records.end", on = Entry, ordered(end))]
pub struct ByEnd;

/// A deletion of a linked record must leave a replacement in the old box.
pub struct KeepCoverage;
impl WorthGate for KeepCoverage {
    const NAME: &'static str = "records.coverage";
    type Entity = Entry;
    fn prepare_scope(_: &Landing) -> Scope<Entry> {
        Scope::changed()
    }
    fn check(_: &Landing, _: &Scope<Entry>, rows: ScopeRows<'_, Entry>) -> Result<(), Violation> {
        for row in rows.iter().filter(|r| r.exists()) {
            match row.get(Entry::END)? {
                36 => {
                    // A gate cannot vote to accept after swallowing an undeclared-index error.
                    let _ = rows.probe::<super::neighbors::Position>(
                        worth_query_host::OrderedProbe::pred((true, 40, 0)),
                    );
                }
                35 => {
                    let hits = rows.probe::<ByEnd>(worth_query_host::OrderedProbe::succ(34))?;
                    if hits.len() != 1 || hits[0].0 != row.id() {
                        return Err(Violation::new("missing candidate"));
                    }
                }
                _ => {}
            }
        }
        for row in rows.iter().filter(|r| !r.exists()) {
            let before = row
                .before()?
                .ok_or_else(|| Violation::new("missing prior"))?;
            if rows.sources_before::<Link>(row.id())?.is_empty() {
                continue;
            }
            let area = before.get(Entry::AREA)?;
            let hits = rows.probe::<ByArea>(area)?;
            if hits.is_empty() || hits.iter().any(|(id, _)| *id == row.id()) {
                return Err(Violation::new("uncovered"));
            }
        }
        Ok(())
    }
}
pub struct Protected;
impl ::worth_query_decl::__macro::WorthDeclaration for Protected {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Protected {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "records.protected",
        &[BranchGateDecl::of::<KeepCoverage>()],
        &[],
    );
}
#[derive(WorthBranch)]
#[worth(name="main",policy=Protected)]
pub struct Main;

worth_program! {
    pub struct Governed;
    name: "governed",



    declare: [Protected, Main, ByArea,ByTag,BySpan,ByEnd, Book,Entry, Change, Link],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_deletion_only_gate_sees_the_former_link_and_only_surviving_hits() {
    let home = worth_query_open::HomeBuilder::<Governed>::new(
        RamMedia::new(&RamDisk::new()),
        super::super::super::fixture::config(),
    )
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let (seeded, _) = editor
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(1)),
            entry_on_last_op(entry(2)),
            RecordOp::RelateEntriesByIdx {
                from_idx: 0,
                to_idx: 1,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (book, leaf) = (seeded.books[0], seeded.entries[1]);
    let delete = || {
        editor
            .act(Run::fresh(Change::ops([RecordOp::DeleteEntry {
                entry: leaf,
            }])))
            .and_then(Acted::executed)
    };
    assert_eq!(
        delete().err().unwrap().kind(),
        worth_query_host::RefusalKind::Gate
    );
    assert!(editor.pin().unwrap().exists(leaf).unwrap());
    let mut replacement = entry(3);
    replacement.area = area(2);
    editor
        .act(Run::fresh(Change::ops([entry_op(book, replacement)])))
        .and_then(Acted::executed)
        .unwrap();
    delete().unwrap();
    assert!(!editor.pin().unwrap().exists(leaf).unwrap());
}

#[test]
fn a_mistyped_gate_probe_cannot_authorize_a_write() {
    let home =
        worth_query_open::HomeBuilder::<Governed>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let (seeded, _) = editor
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(entry(3)),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let id = seeded.entries[0];
    let refused = editor
        .act(Run::fresh(Change::ops([RecordOp::SetEntryEnd {
            entry: id,
            end: 36,
        }])))
        .and_then(Acted::executed);
    assert_eq!(
        refused.err().unwrap().kind(),
        worth_query_host::RefusalKind::Gate
    );
    assert_eq!(editor.pin().unwrap().view(id).unwrap().end, 5);
    editor
        .act(Run::fresh(Change::ops([RecordOp::SetEntryEnd {
            entry: id,
            end: 35,
        }])))
        .and_then(Acted::executed)
        .unwrap();
}

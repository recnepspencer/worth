use super::*;
use worth_query_decl::{
    BranchGateDecl, BranchPolicyDecl, Landing, Scope, ScopeRows, Violation, WorthBranch,
    WorthBranchPolicy, WorthGate,
};
use worth_query_host::SnapshotRead;

#[derive(WorthManagedIndex)]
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
            let key = match row.get(Entry::END)? {
                31 => IndexProbe::Exact(Value::UInt(3)),
                32 => IndexProbe::Exact(Value::text("3")),
                33 => IndexProbe::Range(Value::Int(1), Value::UInt(4)),
                34 => {
                    // A gate cannot vote to accept after swallowing the type error.
                    let _ = rows.probe::<ByEnd>(&IndexProbe::pred([Value::UInt(40)]));
                    continue;
                }
                36 => {
                    let _ = rows
                        .probe::<super::neighbors::Position>(&IndexProbe::pred([Value::Int(40)]));
                    continue;
                }
                35 => {
                    let hits = rows.probe::<ByEnd>(&IndexProbe::succ([Value::Int(34)]))?;
                    if hits.len() != 1 || hits[0].0 != row.id() {
                        return Err(Violation::new("missing candidate"));
                    }
                    continue;
                }
                _ => continue,
            };
            rows.probe::<ByTag>(&key)?;
        }
        for row in rows.iter().filter(|r| !r.exists()) {
            let before = row
                .before()?
                .ok_or_else(|| Violation::new("missing prior"))?;
            if rows.sources_before::<Link>(row.id())?.is_empty() {
                continue;
            }
            let area = before.get(Entry::AREA)?;
            let hits = rows.probe::<ByArea>(&IndexProbe::overlapping(area)?)?;
            if hits.is_empty() || hits.iter().any(|(id, _)| *id == row.id()) {
                return Err(Violation::new("uncovered"));
            }
        }
        Ok(())
    }
}
pub struct Protected;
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
    name: "governed",entities:[Book,Entry], relations:[Link],
    indexes:[ByArea,ByTag,BySpan,ByEnd], actions:[Change],
    branches:[Main], policies:[Protected],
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
    let ((book, leaf), _) = editor
        .act(Run::fresh(who, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            let root = d.insert_owned(book, entry(1))?;
            let leaf = d.insert_owned(book, entry(2))?;
            d.relate::<Link>(root, leaf)?;
            Ok((book, leaf))
        })
        .and_then(Acted::executed)
        .unwrap();
    let delete = || {
        editor
            .act(Run::fresh(who, Change {}), |d, _| d.delete(leaf))
            .and_then(Acted::executed)
    };
    assert_eq!(
        delete().err().unwrap().refusal_kind(),
        worth_query_host::RefusalKind::Gate
    );
    assert!(editor.pin().unwrap().exists(leaf).unwrap());
    editor
        .act(Run::fresh(who, Change {}), |d, _| {
            let replacement = d.insert_owned(book, entry(3))?;
            d.set(replacement, Entry::AREA, area(2))
        })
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
    let (id, _) = editor
        .act(Run::fresh(who, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            d.insert_owned(book, entry(3))
        })
        .and_then(Acted::executed)
        .unwrap();
    for end in [31, 32, 33, 34, 36] {
        let refused = editor
            .act(Run::fresh(who, Change {}), |d, _| {
                d.set(id, Entry::END, end)
            })
            .and_then(Acted::executed);
        assert_eq!(
            refused.err().unwrap().refusal_kind(),
            worth_query_host::RefusalKind::Gate
        );
        assert_eq!(editor.pin().unwrap().view(id).unwrap().end, 5);
    }
    editor
        .act(Run::fresh(who, Change {}), |d, _| d.set(id, Entry::END, 35))
        .and_then(Acted::executed)
        .unwrap();
}

use super::*;
use worth_query_decl::{
    BranchGateDecl, BranchPolicyDecl, Landing, Scope, ScopeRows, Violation, WorthBranch,
    WorthBranchPolicy, WorthGate,
};

/// A deletion of a linked record must leave a replacement in the old box.
pub struct KeepCoverage;
impl WorthGate for KeepCoverage {
    const NAME: &'static str = "records.coverage";
    type Entity = Entry;
    fn prepare_scope(_: &Landing) -> Scope<Entry> {
        Scope::changed()
    }
    fn check(_: &Landing, _: &Scope<Entry>, rows: ScopeRows<'_, Entry>) -> Result<(), Violation> {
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
#[worth(branch="main",policy=Protected)]
pub struct Main;

worth_program! {
    pub struct Governed;
    name: "governed",entities:[Book,Entry], relations:[Link],
    indexes:[ByArea,ByTag,BySpan], actions:[Change],
    branches:[Main], policies:[Protected],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_deletion_only_gate_sees_the_former_link_and_only_surviving_hits() {
    let home = Home::<Governed>::open(
        RamMedia::new(&RamDisk::new()),
        super::super::super::fixture::config(),
    )
    .unwrap()
    .0;
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let ((book, leaf), _) = editor
        .act::<Change, _>(Run::Fresh, who, None, |d| {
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
            .act::<Change, _>(Run::Fresh, who, None, |d| d.delete(leaf))
            .and_then(Acted::executed)
    };
    assert_eq!(
        delete().err().unwrap().kind(),
        worth_query_host::RefusalKind::Gate
    );
    assert!(editor.pin().unwrap().exists(leaf).unwrap());
    editor
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let replacement = d.insert_owned(book, entry(3))?;
            d.set(replacement, Entry::AREA, area(2))
        })
        .and_then(Acted::executed)
        .unwrap();
    delete().unwrap();
    assert!(!editor.pin().unwrap().exists(leaf).unwrap());
}

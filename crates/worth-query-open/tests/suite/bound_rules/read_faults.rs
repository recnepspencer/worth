//! A read the storage fails is not the rule's to answer for. Whichever read
//! it was, and whether the rule then passes or names a violation, the commit
//! refuses with the store's own error and the head stays where it was.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::lowering::{
    ChangedKey, EntityDecl, RuleChanges, RuleDecl, Watch, WorthBoundChangeRule,
    WorthBoundInvariant, WorthEntity, WorthRule,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, Scope, ScopeKey, ScopeRows,
    Violation, WorthEntity, WorthIndex, WorthKey,
};
use worth_query_host::{CommitId, Error, Home, Session};
use worth_query_open::RamDisk;

use super::{config, OWNER};
use crate::suite::fixture::{principal, refused_by, FailingReads};
use crate::suite::lean_vectors::{definition, numbers};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "depot.code_key", version = 1, life = owner)]
pub struct CodeKey {
    pub code: i64,
}

#[derive(WorthEntity)]
#[worth(name = "depot.site", keyed = CodeKey)]
pub struct Site {
    pub code: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "depot.route", from = Site, to = Site)]
pub struct Route;

#[derive(WorthIndex)]
#[worth(name = "depot.code", on = Site, ordered(code))]
pub struct ByCode;

#[worth_query_host::action(name = "depot.plan", writes(Site, Route))]
pub fn plan(d: &mut worth_query_host::Draft<'_, Depot, Plan>, sites: i64) -> Result<(), Error> {
    for code in 0..sites {
        d.insert_keyed(&CodeKey { code }, Site { code })?;
    }
    for code in 1..sites {
        d.relate::<Route>(site(code - 1), site(code))?;
    }
    Ok(())
}

/// Reads the candidate through every accessor of a changed-row rule.
pub struct Routes;
impl WorthBoundChangeRule for Routes {
    const NAME: &'static str = "depot.routes";
    const WATCH: &'static [Watch] = &[Watch::rows::<Site>(), Watch::links::<Route>()];
    const READS: &'static [EntityDecl] = &[Site::ENTITY];
}
impl ::worth_query_decl::__macro::WorthDeclaration for Routes {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Routes {
    const RULE: RuleDecl = RuleDecl::bound_changes::<Routes>();
}

/// Reads past its rows through the lookups of a changed scope.
pub struct Codes;
impl WorthBoundInvariant for Codes {
    const NAME: &'static str = "depot.codes";
    type Entity = Site;
    fn prepare_scope(_: ChangedKey<'_, Site>) -> Scope<Site> {
        Scope::changed()
    }
}
impl ::worth_query_decl::__macro::WorthDeclaration for Codes {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthRule for Codes {
    const RULE: RuleDecl = RuleDecl::bound_invariant::<Codes>();
}

#[worth_query_host::action(name = "depot.program.set_site_code", writes(Site::CODE))]
pub fn set_site_code(
    d: &mut worth_query_host::Draft<'_, Depot, SetSiteCode>,
    row: worth_query_decl::EntityRef<Site>,
    value: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Site::CODE, value)
}

worth_program! {
    pub struct Depot;
    name: "depot.program",



    declare: [Routes, Codes, ByCode, Site, Plan, Route, SetSiteCode],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const WRONG: &str = "wrong depot";

/// Enough sites, each routed to the next, that no page a commit reads for
/// its own row also holds the one the rule asks about.
const SITES: i64 = 6_000;
const NEAR: i64 = 1;
const FAR: i64 = 3_000;

fn near() -> EntityRef<Site> {
    site(NEAR)
}

fn far() -> EntityRef<Site> {
    site(FAR)
}

fn site(code: i64) -> EntityRef<Site> {
    EntityRef::keyed(ScopeKey::DEFAULT, &CodeKey { code }).unwrap()
}

/// One read a rule can make, and whether it failed.
enum Read {
    Rule(fn(&RuleChanges<'_>) -> bool),
    Scope(fn(&ScopeRows<'_, Site>) -> bool),
}

static READS: [(&str, Read); 6] = [
    ("candidate", Read::Rule(|c| c.candidate(far()).is_err())),
    (
        "targets",
        Read::Rule(|c| c.targets::<Route>(far()).is_err()),
    ),
    (
        "sources",
        Read::Rule(|c| c.sources::<Route>(far()).is_err()),
    ),
    (
        "probe",
        Read::Scope(|rows| {
            let far = worth_query_host::OrderedProbe::Exact(FAR);
            rows.probe::<ByCode>(far).is_err()
        }),
    ),
    (
        "targets before",
        Read::Scope(|rows| rows.targets_before::<Route>(near()).is_err()),
    ),
    (
        "sources before",
        Read::Scope(|rows| rows.sources_before::<Route>(near()).is_err()),
    ),
];

impl Read {
    fn rule(&self) -> &'static str {
        match self {
            Read::Rule(_) => Routes::NAME,
            Read::Scope(_) => Codes::NAME,
        }
    }
}

/// What the rules do on the next commit.
#[derive(Clone, Default)]
struct Script {
    /// One past the read to make.
    read: Arc<AtomicUsize>,
    violates: Arc<AtomicBool>,
    /// Whether the disk fails while the rule reads.
    fails: Arc<AtomicBool>,
    failing: FailingReads,
}

impl Script {
    fn read(&self) -> Option<&'static (&'static str, Read)> {
        READS.get(self.read.load(Ordering::SeqCst).checked_sub(1)?)
    }

    /// Makes the read, hides whether it failed, and answers as told.
    fn answer(&self, name: &str, read: impl FnOnce() -> bool) -> Result<(), Violation> {
        let fails = self.fails.load(Ordering::SeqCst);
        let failed = match fails {
            true => self.failing.during(read),
            false => read(),
        };
        assert_eq!(failed, fails, "{name}, and whether the disk failed it");
        match self.violates.load(Ordering::SeqCst) {
            true => Err(Violation::new(WRONG)),
            false => Ok(()),
        }
    }
}

fn open(disk: &RamDisk) -> (Home<Depot>, Script) {
    let (media, failing) = FailingReads::of(disk);
    let script = Script {
        failing,
        ..Script::default()
    };
    let (rule, scope) = (script.clone(), script.clone());
    let (home, _) = worth_query_open::HomeBuilder::<Depot>::new(
        media,
        config().storage(worth_query_open::StoragePolicy {
            max_commit_bytes: 64 << 20,
            ..Default::default()
        }),
    )
    .bind_changes::<Routes>(move |changes| match rule.read() {
        Some((name, Read::Rule(read))) => rule.answer(name, || read(changes)),
        Some((_, Read::Scope(_))) | None => Ok(()),
    })
    .bind_invariant::<Codes>(move |_, rows| match scope.read() {
        Some((name, Read::Scope(read))) => scope.answer(name, || read(&rows)),
        Some((_, Read::Rule(_))) | None => Ok(()),
    })
    .open()
    .unwrap();
    (home, script)
}

fn seeded() -> RamDisk {
    let disk = RamDisk::new();
    let (home, _) = open(&disk);
    let planner = home.session(principal(&home, "planner", OWNER)).unwrap();
    planner.act(Plan { sites: SITES }).unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(planner);
    home.close().unwrap();
    disk
}

/// The planner on a cold reopen of `disk`.
fn reopened(disk: &RamDisk) -> (Home<Depot>, Session<Depot>, Script) {
    let (home, script) = open(disk);
    let (who, _) = worth_query_ops::OpsHome::new(&home)
        .governance()
        .find_principal(b"planner")
        .unwrap();
    let planner = home.session(who).unwrap();
    (home, planner, script)
}

fn renumber(planner: &Session<Depot>, code: i64) -> Result<CommitId, Error> {
    planner
        .observe_publication(|session| {
            session
                .act(SetSiteCode {
                    row: near(),
                    value: code,
                })
                .map_err(worth_query_host::Error::from)
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .map(|(_, committed)| committed.commit().unwrap())
}

#[test]
fn a_read_the_storage_fails_is_never_the_rules_answer() {
    let disk = seeded();
    for (at, (name, _)) in (1..).zip(&READS) {
        for violates in [false, true] {
            // Every page is cold again.
            let (home, planner, script) = reopened(&disk);
            let head = planner.pin().unwrap().commit();
            script.read.store(at, Ordering::SeqCst);
            script.fails.store(true, Ordering::SeqCst);
            script.violates.store(violates, Ordering::SeqCst);
            let refused = renumber(&planner, -1).unwrap_err();
            assert!(script.failing.refused() > 0, "{name} reached no page");
            assert!(
                matches!(&refused, __e if __e.code() == "STORE_MEDIA"),
                "{name}, violates: {violates}: {refused:?}"
            );
            assert_eq!(planner.pin().unwrap().commit(), head, "{name}");
            drop(planner);
            home.close().unwrap();
        }
    }
}

/// The model of `StoppedAttempt.lean` ends each commit as this home does: 0
/// landed, 1 refused by the rule, 2 refused by the store.
#[test]
fn a_hidden_failed_read_replays_the_proved_fault_vector() {
    let lean =
        include_str!("../../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean");
    let disk = seeded();
    let mut observed: Vec<u64> = Vec::new();
    for fails in [false, true] {
        for violates in [false, true] {
            let (home, planner, script) = reopened(&disk);
            script.read.store(1, Ordering::SeqCst);
            script.fails.store(fails, Ordering::SeqCst);
            script.violates.store(violates, Ordering::SeqCst);
            let code = -1 - observed.len() as i64;
            observed.push(match renumber(&planner, code) {
                Ok(_) => 0,
                Err(ref e) if e.invariant().is_some() => 1,
                Err(ref e) if e.code().starts_with("STORE_") => 2,
                Err(other) => panic!("{other:?}"),
            });
            drop(planner);
            home.close().unwrap();
        }
    }
    assert_eq!(observed, numbers(definition(lean, "faultVector")));
}

#[test]
fn the_same_reads_answered_leave_each_rules_own_decision_standing() {
    let (_home, planner, script) = reopened(&seeded());
    for (at, (name, read)) in (1..).zip(&READS) {
        script.read.store(at, Ordering::SeqCst);
        script.violates.store(true, Ordering::SeqCst);
        let head = planner.pin().unwrap().commit();
        let code = -i64::try_from(at).unwrap();
        refused_by(renumber(&planner, code), read.rule(), WRONG);
        assert_eq!(planner.pin().unwrap().commit(), head, "{name}");
        script.violates.store(false, Ordering::SeqCst);
        renumber(&planner, code).unwrap();
    }
}

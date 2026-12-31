//! One world: a home on its own RAM disk, the principals that act in it,
//! and the long-lived surfaces a reader keeps open across steps (four
//! live pages, a live fold, a pinned snapshot, a devtools dock and the
//! governance posture watch). Twin worlds are built identically. Only
//! Bob's hidden writes set them apart.

use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::OpsDraftExt;
use worth_query_ops::OpsSessionExt;

use worth_devtools::{DevToolsDock, TransactionTapConfig};
use worth_query_decl::{Ability, BoundedString, EntityId, EntityRef, Rights, Timestamp};
use worth_query_host::{
    Acted, DurabilityPolicy, ForkGrantCeiling, Grant, GrantTarget, Home, PinnedSnapshot, Run,
    Session, TickSpan, MAIN,
};
use worth_query_open::{ManualClock, RamDisk, RamMedia};
use worth_query_ops::Changes;
use worth_query_ops::{MissedTicks, PostureChange, Temporal};
use worth_signal::DeliveryCursor;
use worth_store::{FaultPlan, MediaCounterSnapshot};

use super::super::certify::Lens;
use super::ops::{answer, Answer};
use super::program::{
    builder, Book, Doc, Docs, Edit, Folder, Ledger, Vault, EDITOR, LIFECYCLE, SCOPE,
};

/// The folders every world files into.
pub const FOLDERS: usize = 3;

/// One home and what is open on it.
pub struct World {
    pub memo: worth_query_open::MemoBudget,
    pub disk: RamDisk,
    pub clock: Arc<ManualClock>,
    pub home: Home<Vault>,
    pub editor: Session<Vault>,
    /// The editor on the feature branch, when one is forked.
    pub feature: Option<Session<Vault>>,
    pub alice: Session<Vault>,
    pub auditor: Session<Vault>,
    pub ids: Ids,
    pub surfaces: Surfaces,
}

/// The durable identities a world is set up with: equal across twins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ids {
    pub editor: EntityId,
    pub alice: EntityId,
    pub bob: EntityId,
    pub group: EntityId,
    pub bobs: EntityId,
    pub folders: [EntityRef<Folder>; FOLDERS],
    pub ledger: EntityRef<Ledger>,
}

/// What alice keeps open across steps, and what each last delivered.
pub struct Surfaces {
    /// The docs page under every pace, and its sizes folded, held through
    /// the certification kit's lens.
    pub docs: Lens<Vault, Docs>,
    pub changes: Changes,
    pub held: PinnedSnapshot<Vault>,
    pub dock: DevToolsDock<Vault>,
    pub postures: DeliveryCursor<PostureChange>,
}

impl World {
    /// A fresh world: principals, grants, folders, a ledger line booked
    /// every second, and a release branch.
    pub fn create() -> Self {
        Self::with_budget(worth_query_open::MemoBudget::default())
    }

    pub fn with_budget(memo: worth_query_open::MemoBudget) -> Self {
        let disk = RamDisk::new();
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let (home, _) = builder(RamMedia::new(&disk), &clock, memo)
            .open()
            .expect("the home opens");
        let ids = setup(&home);
        Self::on(disk, clock, home, ids, memo)
    }

    /// The world reopened on its disk after a crash, with `faults` planned.
    pub fn reopen(
        disk: RamDisk,
        clock: Arc<ManualClock>,
        ids: Ids,
        faults: Option<FaultPlan>,
        memo: worth_query_open::MemoBudget,
    ) -> Self {
        let media = match faults {
            Some(plan) => RamMedia::with_faults(&disk, plan),
            None => RamMedia::new(&disk),
        };
        let (home, _) = builder(media, &clock, memo)
            .open()
            .expect("the home reopens");
        Self::on(disk, clock, home, ids, memo)
    }

    fn on(
        disk: RamDisk,
        clock: Arc<ManualClock>,
        home: Home<Vault>,
        ids: Ids,
        memo: worth_query_open::MemoBudget,
    ) -> Self {
        let session = |who| home.session(who).expect("a session opens");
        let alice = session(ids.alice);
        let surfaces = Surfaces::open(&home, &alice);
        Self {
            editor: session(ids.editor),
            auditor: session(ids.bob),
            memo,
            feature: None,
            alice,
            surfaces,
            ids,
            home,
            clock,
            disk,
        }
    }

    /// The durable media counters that a write moves.
    pub fn writes(&self) -> MediaCounterSnapshot {
        let mut counters = worth_query_ops::OpsHome::new(&self.home).media_counters();
        (counters.reads, counters.read_bytes) = (0, 0);
        counters
    }

    /// Forks feature branch `n` from the main line and moves the feature
    /// session onto it; a fork from the release branch, which its declared
    /// protection forbids, is refused.
    pub fn fork(&mut self, n: u64) -> Answer {
        let durable = DurabilityPolicy::PowerLossDurable;
        let made = (self.editor.branches()).fork(
            &format!("feature/{n}"),
            durable,
            ForkGrantCeiling::inherit_all(),
        );
        let release = self.home.session(self.ids.editor).and_then(|session| {
            let release = session.branches().lookup("release/1")?;
            session.branches().switch(release)?;
            session.branches().create("from-release")
        });
        assert!(
            release.is_err(),
            "a release branch forked despite forbid_branch_from"
        );
        let Ok(feature) = made else {
            return answer(made, |_| Answer::Done);
        };
        let session = self.home.session(self.ids.editor).expect("a session opens");
        (session.branches().switch(feature)).expect("switches to the feature");
        self.feature = Some(session);
        Answer::Forked {
            feature,
            release: release.map(|_| ()).map_err(|error| error.spec().code),
        }
    }

    pub fn advance(&self, micros: u64) {
        self.clock
            .advance(Duration::from_micros(micros))
            .expect("the clock advances");
    }
}

impl Surfaces {
    fn open(home: &Home<Vault>, alice: &Session<Vault>) -> Self {
        let docs =
            Lens::open(alice, || Docs, Some(Doc::SIZE.unplaced())).expect("the docs lens opens");
        let dock = DevToolsDock::attach(home, TransactionTapConfig::new(), || {}).expect("docks");
        Self {
            docs,
            changes: alice.changes().expect("watch Alice's changes"),
            held: alice.pin().expect("pins"),
            dock,
            postures: worth_query_ops::OpsHome::new(home)
                .governance()
                .watch_postures()
                .expect("watches postures"),
        }
    }
}

/// Registers every principal and grant, the folders, the ledger line the
/// schedule books, and a release branch.
pub(super) fn setup(home: &Home<Vault>) -> Ids {
    let register = |name: &str| {
        home.govern(|tx| tx.set_principal(name.as_bytes(), true))
            .map(|(answer, _)| answer)
            .expect("registers")
    };
    let (editor, alice, bob) = (register("editor"), register("alice"), register("bob"));
    let (group, bobs) = (register("group"), register("bobs"));
    let on_main = [EDITOR, LIFECYCLE].concat();
    for (label, who, target, abilities) in [
        ("editor rows", editor, GrantTarget::Scope(SCOPE), EDITOR),
        (
            "editor main",
            editor,
            GrantTarget::Branch(MAIN),
            &on_main[..],
        ),
        ("bob rows", bob, GrantTarget::Scope(SCOPE), EDITOR),
        ("bob main", bob, GrantTarget::Branch(MAIN), &on_main[..]),
        (
            "alice main",
            alice,
            GrantTarget::Branch(MAIN),
            &[Ability::Enter],
        ),
    ] {
        let grant = Grant::allow(
            worth_query_host::grant_named(label.as_bytes()),
            who,
            Rights::of(abilities),
            target,
        );
        home.govern(|tx| tx.grant(&grant))
            .map(|_| ())
            .expect("grants");
    }
    let session = home.session(editor).expect("a session opens");
    let (folders, ledger) = session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            let mut folders = Vec::new();
            for label in ["first", "second", "third"] {
                let label = BoundedString::new(label).expect("a label");
                folders.push(w.insert(Folder { label, pin: None })?);
            }
            Ok((folders, w.insert(Ledger { amount: 0 })?))
        })
        .and_then(Acted::executed)
        .expect("folders land")
        .0;
    let folders: [EntityRef<Folder>; FOLDERS] = folders.try_into().expect("three folders");
    let read = Rights::of(&[Ability::Read]);
    let first = worth_query_host::grant_named(&grant_label(0));
    let grant = Grant::allow(first, alice, read, GrantTarget::Entity(folders[0].id()));
    home.govern(|tx| tx.grant(&grant))
        .map(|_| ())
        .expect("grants alice the first folder");
    let every = Temporal::Interval {
        period: TickSpan::new(1_000_000).expect("a period"),
        missed: MissedTicks::CollapseToOne,
    };
    session
        .act(Run::fresh(ledger, Book { ledger }), |w, _| {
            w.schedule::<Book>(b"book", every)
        })
        .and_then(Acted::executed)
        .expect("the schedule lands");
    (session.branches().create("release/1")).expect("a release branch");
    Ids {
        editor,
        alice,
        bob,
        group,
        bobs,
        folders,
        ledger,
    }
}

/// The label of alice's direct grant on folder `folder`.
pub fn grant_label(folder: usize) -> Vec<u8> {
    format!("alice folder {folder}").into_bytes()
}

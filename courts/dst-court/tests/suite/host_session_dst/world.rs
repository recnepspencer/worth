//! One world: a home on its own RAM disk, the principals that act in it,
//! and the long-lived surfaces a reader keeps open across steps (four
//! live pages, a live fold, a pinned snapshot, a devtools dock and the
//! governance posture watch). Twin worlds are built identically; only the
//! hidden writes of the second set them apart.

use std::sync::Arc;
use std::time::Duration;

use worth_devtools::{DevToolsDock, TransactionTapConfig};
use worth_query_decl::{BoundedString, EntityRef};
use worth_query_host::{
    Ability, Acted, DisclosedEntity, DurabilityPolicy, EntityId, Folded, ForkGrantCeiling, Grant,
    GrantTarget, Home, Live, ManualClock, MissedTicks, Pace, PinnedSnapshot, PostureWatch, RamDisk,
    RamMedia, Rights, Run, Session, Temporal, TickSpan, Timestamp, MAIN,
};
use worth_store::{FaultPlan, MediaCounterSnapshot};

use super::ops::{answer, Answer};
use super::program::{
    builder, Book, Doc, Docs, Edit, Folder, Ledger, Vault, EDITOR, LIFECYCLE, SCOPE,
};

/// The folders every world files into.
pub const FOLDERS: usize = 3;

/// One home and what is open on it.
pub struct World {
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

/// A live page, the rows its frames built, and the digest of the page as
/// of the last frame.
pub type Watched = (Live<Vault, Docs>, Vec<DisclosedEntity<Doc>>, Option<String>);

/// What alice keeps open across steps, and what each last delivered.
pub struct Surfaces {
    /// Immediate, debounced, leading-throttled and trailing-throttled.
    pub watches: Vec<Watched>,
    pub total: Live<Vault, Docs, Folded>,
    pub held: PinnedSnapshot<Vault>,
    pub dock: DevToolsDock<Vault>,
    pub postures: PostureWatch,
}

pub const POLICIES: [&str; 4] = [
    "immediate",
    "debounce",
    "throttle-leading",
    "throttle-trailing",
];

fn pace(index: usize) -> Pace {
    let span = TickSpan::new(2_000_000).expect("a span");
    match index {
        0 => Pace::immediate(),
        1 => Pace::debounce(span),
        2 => Pace::throttle(span, true),
        _ => Pace::throttle(span, false),
    }
}

impl World {
    /// A fresh world: principals, grants, folders, a ledger line booked
    /// every second, and a release branch.
    pub fn create() -> Self {
        let disk = RamDisk::new();
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let (home, _) = builder(RamMedia::new(&disk), &clock)
            .open()
            .expect("the home opens");
        let ids = setup(&home);
        Self::on(disk, clock, home, ids, None)
    }

    /// The world reopened on its disk after a crash, with `faults` planned.
    pub fn reopen(
        disk: RamDisk,
        clock: Arc<ManualClock>,
        ids: Ids,
        faults: Option<FaultPlan>,
    ) -> Self {
        let media = match faults {
            Some(plan) => RamMedia::with_faults(&disk, plan),
            None => RamMedia::new(&disk),
        };
        let (home, _) = builder(media, &clock).open().expect("the home reopens");
        Self::on(disk, clock, home, ids, None)
    }

    fn on(
        disk: RamDisk,
        clock: Arc<ManualClock>,
        home: Home<Vault>,
        ids: Ids,
        feature: Option<Session<Vault>>,
    ) -> Self {
        let session = |who| home.session(who).expect("a session opens");
        let alice = session(ids.alice);
        let surfaces = Surfaces::open(&home, &alice);
        Self {
            editor: session(ids.editor),
            auditor: session(ids.bob),
            feature,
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
        let mut counters = self.home.media_counters();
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
        let watches = (0..POLICIES.len())
            .map(|index| {
                let live = alice.live(Docs, pace(index)).expect("a live page opens");
                (live, Vec::new(), None)
            })
            .collect();
        let dock = DevToolsDock::attach(home, TransactionTapConfig::new(), || {}).expect("docks");
        Self {
            watches,
            total: (alice.live(Docs, Pace::immediate()))
                .expect("a live fold opens")
                .fold(Doc::SIZE),
            held: alice.pin().expect("pins"),
            dock,
            postures: home
                .governance()
                .watch_postures()
                .expect("watches postures"),
        }
    }
}

/// Registers every principal and grant, the folders, the ledger line the
/// schedule books, and a release branch.
fn setup(home: &Home<Vault>) -> Ids {
    let governance = home.governance();
    let register = |name: &str| {
        governance
            .register_principal(name.as_bytes())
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
            governance.grant_id(label.as_bytes()),
            who,
            Rights::of(abilities),
            target,
        );
        governance.grant(&grant).expect("grants");
    }
    let session = home.session(editor).expect("a session opens");
    let (folders, ledger) = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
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
    let first = governance.grant_id(&grant_label(0));
    let grant = Grant::allow(first, alice, read, GrantTarget::Entity(folders[0].id()));
    governance
        .grant(&grant)
        .expect("grants alice the first folder");
    let every = Temporal::Interval {
        period: TickSpan::new(1_000_000).expect("a period"),
        missed: MissedTicks::CollapseToOne,
    };
    session
        .act::<Book, _>(Run::Fresh, ledger.id(), None, |w| {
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

//! The relation-bound Drive script: one doc filed in the folder Alice is
//! granted, moved between folders; Alice's and Bob's grants, a window
//! lapsing, the memo, a live fold, a pin and a live page; and a
//! revocation whose commit outcome is unknown (the store crashes after
//! syncing it), settled by reopen.

use crate::suite::fixture::sized;
use crate::suite::one_job::AskOnce;
use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{Ability, EntityId, EntityRef, Rights, Timestamp};
use worth_query_host::{
    Acted, Aggregate, Grant, GrantTarget, Home, LivePage, Pace, PinnedSnapshot, Run, Session,
    SnapshotRead, MAIN,
};
use worth_query_open::{HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::DisclosureFingerprint;
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::super::fixture::{
    clock, observed, rights_on, text, Doc, Docs, Drive, DriveEdit, DriveOp, DriveOps, Folder, Held,
    Memo, RefileDoc, SeenSize, EDITOR as EDIT, HOME, SCOPE,
};
use super::{flag, same_as_committed, Answer, Op, Trace, ALICE, BOB, TICK_MICROS};

const DRIVE_SESSION: &str = include_str!("../../../../../proofs/quint/host/drive_session.itf.json");

/// The folders and the doc, and who is who.
struct Cast {
    first: EntityRef<Folder>,
    second: EntityRef<Folder>,
    doc: EntityRef<Doc>,
    alice: EntityId,
    bob: EntityId,
    editor: EntityId,
}

/// What the script holds open in the current home.
struct Open {
    home: Home<Drive>,
    alice: Session<Drive>,
    editor: Session<Drive>,
    aggregate: Option<LivePage<Drive, Docs>>,
    watch: Option<Held<Drive, Docs>>,
    pin: Option<(PinnedSnapshot<Drive>, DisclosureFingerprint)>,
}

struct Script {
    clock: Arc<ManualClock>,
    disk: RamDisk,
    cast: Cast,
    open: Option<Open>,
    grants: [u32; 2],
    filed: i64,
    last: DisclosureFingerprint,
    unknown: bool,
}

fn config(clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_open::CursorKey::new([7; 32]),
    )
}

fn allow(home: &Home<Drive>, (who, label): (EntityId, &str), rights: &[Ability], on: GrantTarget) {
    let id = worth_query_host::grant_named(label.as_bytes());
    home.govern(|tx| tx.grant(&Grant::allow(id, who, rights_on(on, rights), on)))
        .unwrap();
}

/// An editor's drive with two folders and a doc of size 7 filed in the
/// first; Alice granted the first folder (and entering `MAIN`, which
/// discloses no row), Bob registered with nothing.
fn start() -> Script {
    let (clock, disk) = (clock(), RamDisk::new());
    let home = sized(worth_query_open::HomeBuilder::<Drive>::new(
        RamMedia::new(&disk),
        config(&clock),
    ))
    .open()
    .unwrap()
    .0;
    let [alice, bob, editor] = [&b"alice"[..], b"bob", b"editor"]
        .map(|name| home.govern(|tx| tx.set_principal(name, true)).unwrap().0);
    allow(
        &home,
        (editor, "editor rows"),
        EDIT,
        GrantTarget::Scope(SCOPE),
    );
    allow(
        &home,
        (editor, "editor main"),
        EDIT,
        GrantTarget::Branch(MAIN),
    );
    let out = (home.session(editor).unwrap())
        .act(Run::fresh(DriveEdit {
            batch: DriveOps {
                ops: vec![
                    DriveOp::InsertFolder {
                        scope: None,
                        label: text("first"),
                    },
                    DriveOp::InsertFolder {
                        scope: None,
                        label: text("second"),
                    },
                    DriveOp::InsertDoc {
                        scope: None,
                        size: 7,
                    },
                    DriveOp::FileLastDocInFolder { folder_idx: 0 },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let (first, second, doc) = (out.folders[0], out.folders[1], out.docs[0]);
    allow(
        &home,
        (alice, "alice 0"),
        &[Ability::Read],
        GrantTarget::Entity(first.id()),
    );
    allow(&home, (alice, "alice@main"), &[], GrantTarget::Branch(MAIN));
    let cast = Cast {
        first,
        second,
        doc,
        alice,
        bob,
        editor,
    };
    let open = held(home, &cast);
    let last = fingerprint(&open.alice);
    Script {
        clock,
        disk,
        cast,
        open: Some(open),
        grants: [0; 2],
        filed: 1,
        last,
        unknown: false,
    }
}

fn held(home: Home<Drive>, cast: &Cast) -> Open {
    let (alice, editor) = (
        home.session(cast.alice).unwrap(),
        home.session(cast.editor).unwrap(),
    );
    Open {
        home,
        alice,
        editor,
        aggregate: None,
        watch: None,
        pin: None,
    }
}

/// The fold as of a poll now: its count and sum.
fn folded(live: &mut LivePage<Drive, Docs>) -> Answer {
    live.poll().unwrap();
    let Aggregate { count, sum, .. } = live.folded().unwrap();
    ("ok", i64::try_from(count).unwrap(), sum)
}

fn fingerprint(session: &Session<Drive>) -> DisclosureFingerprint {
    session.pin().unwrap().disclosure_fingerprint().unwrap()
}

impl Script {
    fn open(&mut self) -> &mut Open {
        self.open.as_mut().unwrap()
    }

    fn step(&mut self, op: Op) -> Answer {
        let (a, b, _) = op.args;
        let doc = self.cast.doc;
        match op.op {
            "advance" => {
                let micros = u64::try_from(a * TICK_MICROS).unwrap();
                self.clock.advance(Duration::from_micros(micros)).unwrap();
                ("ok", 0, 0)
            }
            "edit" => {
                (self.open().editor)
                    .act(Run::fresh(crate::suite::fixture::SetDocSize {
                        doc,
                        size: b,
                    }))
                    .and_then(Acted::executed)
                    .unwrap();
                ("ok", 0, 0)
            }
            "refile" => {
                let folders = [self.cast.first, self.cast.second];
                let folder = |n: i64| folders[usize::try_from(n - 1).unwrap()];
                let (from, to) = (folder(self.filed), folder(b));
                (self.open().editor)
                    .act(Run::fresh(RefileDoc { doc, from, to }))
                    .and_then(Acted::executed)
                    .unwrap();
                self.filed = b;
                ("ok", 0, 0)
            }
            "grant" => {
                self.grants[usize::try_from(op.who).unwrap()] += 1;
                let (who, id) = (self.principal(op.who), self.label(op.who));
                let id = worth_query_host::grant_named(id.as_bytes());
                let target = GrantTarget::Entity(self.cast.first.id());
                let grant = Grant::allow(id, who, Rights::of(&[Ability::Read]), target);
                let grant = match a {
                    -1 => grant,
                    off => grant.expiring_at(self.at(off)),
                };
                self.open().home.govern(|tx| tx.grant(&grant)).unwrap();
                ("ok", 0, 0)
            }
            "revoke" => {
                self.revoke(op.who).unwrap();
                ("ok", 0, 0)
            }
            "revokeUnknown" => {
                assert!(self.revoke(ALICE).is_err(), "the store crashes under it");
                self.unknown = true;
                ("indeterminate", 0, 0)
            }
            "reopen" => self.reopen(a == 1),
            "memo" => self.memo(),
            "fp" => {
                let now = fingerprint(&self.open().alice);
                let same = std::mem::replace(&mut self.last, now) == now;
                (if same { "same" } else { "moved" }, 0, 0)
            }
            "pin" => {
                let pinned = self.open().alice.pin().unwrap();
                let (exists, at) = (pinned.exists(doc).unwrap(), pinned.disclosure_fingerprint());
                self.open().pin = Some((pinned, at.unwrap()));
                ("ok", flag(exists), 0)
            }
            "pinCheck" => {
                let (pinned, at) = self.open().pin.as_ref().unwrap();
                let moved = pinned.disclosure_fingerprint().unwrap() != *at;
                ("ok", flag(pinned.exists(doc).unwrap()), flag(moved))
            }
            "aggOpen" => {
                let live = self.open().alice.live(Docs, Pace::immediate()).unwrap();
                self.open().aggregate = Some(live.with_fold(Doc::SIZE));
                folded(self.open().aggregate.as_mut().unwrap())
            }
            "aggRefresh" => folded(self.open().aggregate.as_mut().unwrap()),
            "watch" => {
                let live = self.open().alice.live(Docs, super::pace(a)).unwrap();
                self.open().watch = Some(Held::new(live));
                ("ok", 0, 0)
            }
            "poll" => super::poll(self.open().watch.as_mut().unwrap()),
            other => panic!("the drive script has no `{other}`"),
        }
    }

    fn principal(&self, who: i64) -> EntityId {
        if who == BOB {
            self.cast.bob
        } else {
            self.cast.alice
        }
    }

    fn label(&self, who: i64) -> String {
        format!("{who} {}", self.grants[usize::try_from(who).unwrap()])
    }

    fn at(&mut self, ticks: i64) -> Timestamp {
        let now = self.open().home.clock().unwrap().unix_micros();
        Timestamp::from_unix_micros(now + ticks * TICK_MICROS)
    }

    fn revoke(&mut self, who: i64) -> Result<(), worth_query_host::Error> {
        let label = match (who, self.grants[usize::try_from(who).unwrap()]) {
            (ALICE, 0) => "alice 0".to_owned(),
            _ => self.label(who),
        };
        let target = GrantTarget::Entity(self.cast.first.id());
        let id = worth_query_host::grant_named(label.as_bytes());
        self.open()
            .home
            .govern(|tx| tx.revoke(target, id))
            .map(|_| ())
    }

    /// Row 0 through the memo: its size as Alice sees it, or -1.
    fn memo(&mut self) -> Answer {
        let doc = self.cast.doc;
        let open = self.open();
        let pinned = match open.alice.pin() {
            Ok(pin) => pin,
            Err(ref err) if matches!(worth_query_runtime::error_inner(err), worth_query_runtime::ErrorInner::Relational(error) if **error == worth_relational::Error::Poisoned) => {
                return ("withheld", 0, 0)
            }
            Err(other) => panic!("unexpected pin refusal: {other}"),
        };
        let (size, memo) = observed(&open.home, || pinned.once::<SeenSize>(doc).unwrap());
        let memo = match memo {
            Memo::Reused => "reused",
            Memo::Produced => "produced",
        };
        (memo, size, 0)
    }

    /// Drops every handle into the home and opens it again; `arm` arms a
    /// crash right after the next sync, so the next authority write's
    /// outcome is unknown. The reopen settles an unknown revocation: 1 when
    /// it landed.
    fn reopen(&mut self, arm: bool) -> Answer {
        self.open = None;
        let media = match arm {
            false => RamMedia::new(&self.disk),
            true => {
                let opening = sized(worth_query_open::HomeBuilder::<Drive>::new(
                    RamMedia::new(&self.disk),
                    config(&self.clock),
                ))
                .open();
                let syncs = worth_query_ops::OpsHome::new(&opening.unwrap().0)
                    .media_counters()
                    .file_syncs();
                let plan = FaultPlan::crash_at(MediaOp::Sync, syncs + 1, FaultEffect::CrashAfter);
                RamMedia::with_faults(&self.disk, plan)
            }
        };
        let home = sized(worth_query_open::HomeBuilder::<Drive>::new(
            media,
            config(&self.clock),
        ))
        .open()
        .unwrap()
        .0;
        self.open = Some(held(home, &self.cast));
        let landed = std::mem::take(&mut self.unknown)
            && !self
                .open()
                .alice
                .pin()
                .unwrap()
                .exists(self.cast.doc)
                .unwrap();
        ("ok", flag(landed), 0)
    }
}

#[test]
fn a_relation_bound_home_replays_through_the_host_model() {
    let mut trace = Trace::new();
    let mut state: Option<Script> = None;
    for step in super::scripts::drive() {
        let answer = match step.op {
            "open" => {
                state = Some(start());
                ("ok", flag(true), 0)
            }
            _ => state.as_mut().unwrap().step(step),
        };
        trace.push(step, answer);
    }
    same_as_committed("drive_session.itf.json", DRIVE_SESSION, &trace.render());
}

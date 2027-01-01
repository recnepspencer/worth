//! Lose a process just before WAL append or lose the acknowledgement of
//! a successful sync. Reopen the same directory in a different process.
use super::super::super::{
    directory_open::in_directory,
    fixture::{clock, HOME},
};
use super::super::program::{member, AllocSpec, BankHooks, Reserve, TELLER};
use super::{add, open_account, open_hub, pair, Account, Bank, NORTH};
use std::{
    fs,
    path::Path,
    process::{self, Command},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::{Delivery, IdempotencyKey, Session};
use worth_query_open::{CursorKey, FsMedia, HomeConfig};
use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, SyncStrength, WriterLease,
};

fn reserve(
    session: &Session<Bank>,
    owner: EntityRef<Account>,
) -> Result<Option<EntityRef<super::super::program::Allocation>>, worth_query_host::Error> {
    let run = Some(IdempotencyKey::unbounded([7; 32]));
    {
        let request = Reserve {
            owner,
            summary: None,
            allocations: worth_query_decl::BoundedVec::new(vec![AllocSpec {
                account: owner,
                pocket: 7,
                usd_cents: -60,
            }])
            .unwrap(),
            notice_operation: Some(60),
            check_initial_sum: Some(100),
        };
        match run {
            Some(key) => session.act_keyed(key, request),
            None => session.act(request),
        }
    }
}

fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
}

fn writer(path: &Path, after: bool) -> ! {
    let armed = Arc::new(AtomicBool::new(false));
    let media = LoseReply {
        disk: FsMedia::open(path).unwrap(),
        armed: armed.clone(),
        after,
    };
    let (home, _) =
        super::super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(media, config()))
            .provide(BankHooks::default())
            .open()
            .unwrap();
    let teller = member(&home, "teller", TELLER);
    let owner = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
    add(&teller, owner, 100);
    fs::write(path.with_extension("owner"), owner.id().to_le_bytes()).unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    armed.store(true, Ordering::SeqCst);
    let lost = reserve(&teller, owner);
    let lost = lost.unwrap_err();
    assert!(lost.is_indeterminate() && lost.is_fatal());
    assert!(!lost.is_retryable());
    assert_eq!(lost.external_refusal().1, None);
    assert!(after && !armed.load(Ordering::SeqCst));
    process::exit(42)
}

#[test]
fn retry_after_wal_uncertainty_recovers_one_hold_and_one_effect() {
    const CHILD: &str = "WORTH_KEYED_HOLD";
    if let Some(path) = std::env::var_os(CHILD) {
        writer(
            Path::new(&path),
            std::env::var("WORTH_HOLD_CUT").unwrap() == "after",
        );
    }
    for (cut, code) in [("before", 41), ("after", 42)] {
        in_directory(cut, |path| {
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "suite::bank_world::pocket_actions::keyed::retry_after_wal_uncertainty_recovers_one_hold_and_one_effect"])
                .env(CHILD, path).env("WORTH_HOLD_CUT", cut).status().unwrap();
            assert_eq!(status.code(), Some(code));
            let owner = EntityRef::new(EntityId::from_le_bytes(
                fs::read(path.with_extension("owner"))
                    .unwrap()
                    .try_into()
                    .unwrap(),
            ))
            .unwrap();
            let (home, report) =
                super::super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
                    FsMedia::open(path).unwrap(),
                    config(),
                ))
                .provide(BankHooks::default())
                .open()
                .unwrap();
            assert!(report.from_checkpoint);
            let teller = home
                .session(
                    worth_query_ops::OpsHome::new(&home)
                        .governance()
                        .find_principal(b"teller")
                        .unwrap()
                        .0,
                )
                .unwrap();
            let expected = if cut == "before" { (1, 100) } else { (2, 40) };
            assert_eq!(pair(&teller.pin().unwrap(), owner, 7), expected);
            let recovered = worth_query_ops::OpsHome::new(&home).due_effects(8).unwrap();
            assert_eq!(recovered.len(), usize::from(cut == "after"));
            let (made, delivery) = teller.observe_delivery(|s| reserve(s, owner)).unwrap();
            let effect = match &delivery {
                Some(Delivery::Published(receipt)) if cut == "before" => receipt.effects(),
                Some(Delivery::Replayed(receipt)) if cut == "after" => {
                    assert_eq!(receipt.effects(), &[recovered[0].id()]);
                    receipt.effects()
                }
                other => panic!("unexpected delivery after {cut}: {other:?}"),
            };
            assert!(made.is_some());
            let (retry, again) = teller.observe_publication(|s| reserve(s, owner)).unwrap();
            assert_eq!(retry, made);
            assert!(again.is_none());
            let due = worth_query_ops::OpsHome::new(&home).due_effects(8).unwrap();
            assert_eq!(due.len(), 1);
            assert_eq!(effect, &[due[0].id()]);
            assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (2, 40));
        });
    }
}

struct LoseReply {
    disk: FsMedia,
    armed: Arc<AtomicBool>,
    after: bool,
}

impl Media for LoseReply {
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        if !self.after
            && self.armed.load(Ordering::SeqCst)
            && name.starts_with("wal/")
            && !bytes.is_empty()
        {
            process::exit(41);
        }
        self.disk.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        let achieved = self.disk.sync(name, strength)?;
        if self.after && name.starts_with("wal/") && self.armed.swap(false, Ordering::SeqCst) {
            return Err(Error::Crashed);
        }
        Ok(achieved)
    }
    fn lock(&self) -> Result<WriterLease, Error> {
        self.disk.lock()
    }
    fn exclude_readers(&self, name: &str) -> Result<Option<worth_store::ReaderExclusion>, Error> {
        self.disk.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.disk.read_range(name, offset, len)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.disk.write_at(name, offset, bytes)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.disk.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.disk.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.disk.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.disk.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.disk.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.disk.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.disk.observer()
    }
}

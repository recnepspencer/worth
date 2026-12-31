use super::{counted_dock, disclosed, insert_in, owner, ram_home, row_view, task, Desk, PUBLIC};
use std::sync::{atomic::Ordering, Arc, Mutex};
use worth_query_decl::{Ability, Rights, Timestamp};
use worth_query_host::{Grant, GrantTarget, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock};
use worth_store::{
    AchievedDurability, Error, Media, MediaCounterObserver, RamDisk, RamMedia, SyncStrength,
    WriterLease,
};

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_catalog_grant_expires_while_the_selected_branch_stays_readable() -> Test {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(100)));
    let config = HomeConfig::new(
        super::super::fixture::HOME,
        clock.clone(),
        CursorKey::new([7; 32]),
    );
    let home = worth_query_open::HomeBuilder::<Desk>::new(RamMedia::new(&RamDisk::new()), config)
        .open()?
        .0;
    let editor = owner(&home);
    let branch = editor.branches().create("temporary review")?;
    let who = home.govern(|tx| tx.set_principal(b"viewer", true))?.0;
    let rights = Rights::of(&[Ability::Read, Ability::Enter]);
    let until = Timestamp::from_unix_micros(110);
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"main"),
            who,
            rights,
            GrantTarget::Branch(MAIN),
        ))
    })?;
    home.govern(|tx| {
        tx.grant(
            &Grant::allow(
                worth_query_host::grant_named(b"review"),
                who,
                rights,
                GrantTarget::Branch(branch),
            )
            .expiring_at(until),
        )
    })?;
    let viewer = home.session(who)?;
    let (mut dock, _) = counted_dock(&home);
    assert!(dock.refresh(&viewer)?);
    assert!(disclosed(&dock).contains("temporary review"));
    assert_eq!(dock.next_wake(), Some(until));
    clock.advance(std::time::Duration::from_micros(10))?;
    assert!(dock.refresh(&viewer)?);
    assert!(!disclosed(&dock).contains("temporary review"));
    assert_eq!(dock.next_wake(), None);
    assert!(!dock.refresh(&viewer)?);
    Ok(())
}

#[test]
fn requesting_a_reload_preserves_the_next_repaint() -> Test {
    let home = ram_home();
    let editor = owner(&home);
    let (mut dock, wakes) = counted_dock(&home);
    dock.refresh(&editor)?;
    dock.invalidate();
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    insert_in(&editor, PUBLIC, "visible", task("visible", 1));
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(dock.refresh(&editor)?);
    assert!(disclosed(&dock).contains("visible"));
    assert!(!dock.refresh(&editor)?);
    Ok(())
}

// The dock reads media counters after building the journal and before
// revalidating it. Land one ordinary edit at precisely that boundary.
type Edit = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;
struct DuringRefresh(RamMedia, Edit);

impl Media for DuringRefresh {
    fn observer(&self) -> MediaCounterObserver {
        let edit = self.1.lock().expect("edit lock").take();
        if let Some(edit) = edit {
            edit();
        }
        self.0.observer()
    }
    fn lock(&self) -> Result<WriterLease, Error> {
        self.0.lock()
    }
    fn exclude_readers(&self, name: &str) -> Result<Option<worth_store::ReaderExclusion>, Error> {
        self.0.exclude_readers(name)
    }

    fn read_range(&self, name: &str, at: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.0.read_range(name, at, len)
    }
    fn write_at(&self, name: &str, at: u64, bytes: &[u8]) -> Result<(), Error> {
        self.0.write_at(name, at, bytes)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.0.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.0.sync(name, strength)
    }
    fn sync_namespace(&self, name: &str) -> Result<(), Error> {
        self.0.sync_namespace(name)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.0.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.0.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.0.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.0.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.0.stat(name)
    }
}

#[test]
fn a_same_branch_commit_during_refresh_preserves_the_model_and_subscription() -> Test {
    let edit = Edit::default();
    let home =
        super::super::fixture::open_on(DuringRefresh(RamMedia::new(&RamDisk::new()), edit.clone()));
    let editor = owner(&home);
    let original = insert_in(&editor, PUBLIC, "original", task("original", 1));
    let (mut dock, wakes) = counted_dock(&home);
    dock.refresh(&editor)?;
    dock.inspect(row_view(&editor, original));
    let writer = home.session(editor.principal())?;
    *edit.lock().expect("edit lock") = Some(Box::new(move || {
        insert_in(&writer, PUBLIC, "during walk", task("during walk", 2));
    }));
    dock.invalidate();
    assert!(dock.refresh(&editor)?);
    assert!(!disclosed(&dock).contains("during walk"));
    assert_eq!(
        dock.model()
            .view
            .as_ref()
            .expect("still visible")
            .rows
            .len(),
        1
    );
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(dock.refresh(&editor)?);
    assert!(disclosed(&dock).contains("during walk"));
    insert_in(&editor, PUBLIC, "still watching", task("still watching", 3));
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    Ok(())
}

#[test]
fn a_hidden_commit_during_refresh_leaves_the_dock_idle() -> Test {
    let edit = Edit::default();
    let home =
        super::super::fixture::open_on(DuringRefresh(RamMedia::new(&RamDisk::new()), edit.clone()));
    let editor = owner(&home);
    let viewer = super::contractor(&home);
    let (mut dock, wakes) = counted_dock(&home);
    dock.refresh(&viewer)?;
    let before = disclosed(&dock);
    *edit.lock().expect("edit lock") = Some(Box::new(move || {
        insert_in(&editor, super::HIDDEN, "hidden", task("hidden", 2));
    }));
    dock.invalidate();
    assert!(dock.refresh(&viewer)?);
    assert!(edit.lock().expect("edit lock").is_none());
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert!(!dock.refresh(&viewer)?);
    assert_eq!(disclosed(&dock), before);
    Ok(())
}

#[test]
fn a_catalog_change_during_refresh_clears_disclosure_but_keeps_waking() -> Test {
    let edit = Edit::default();
    let home =
        super::super::fixture::open_on(DuringRefresh(RamMedia::new(&RamDisk::new()), edit.clone()));
    let editor = owner(&home);
    let original = insert_in(&editor, PUBLIC, "original", task("original", 1));
    let (mut dock, wakes) = counted_dock(&home);
    dock.refresh(&editor)?;
    dock.inspect(row_view(&editor, original));
    let writer = home.session(editor.principal())?;
    *edit.lock().expect("edit lock") = Some(Box::new(move || {
        writer
            .branches()
            .create("during walk")
            .expect("create racing branch");
    }));
    dock.invalidate();
    assert!(
        matches!(dock.refresh(&editor), Err(worth_devtools::Error::Host(error))
        if error.code() == "HOST_SNAPSHOT_STALE")
    );
    assert!(dock.model().view.is_none());
    assert!(dock.model().health.is_none());
    assert!(wakes.load(Ordering::SeqCst) > 0);
    let before = wakes.load(Ordering::SeqCst);
    insert_in(&editor, PUBLIC, "after race", task("after race", 2));
    assert!(wakes.load(Ordering::SeqCst) > before);
    assert!(dock.refresh(&editor)?);
    assert!(disclosed(&dock).contains("during walk"));
    assert!(disclosed(&dock).contains("after race"));
    assert!(dock
        .model()
        .view
        .as_ref()
        .expect("reloaded view")
        .rows
        .is_empty());
    Ok(())
}

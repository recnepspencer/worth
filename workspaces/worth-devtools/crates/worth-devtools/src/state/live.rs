//! Push subscriptions. Each marks the dock dirty and wakes the app; none
//! polls. Every guard is owned, so a Home with DevTools docked still retires.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use worth_query_host::facade::branches::BranchCatalogWatch;
use worth_query_host::facade::diagnostics::{TransactionTapConfig, TransactionTapGuard};
use worth_query_host::facade::WorthQueryCommitWatchGuard;
use worth_query_host::{Home, InstallableProgram, Session};

/// The tap keeps this many unread events and refusals; older ones count as dropped.
const TAP_CAPACITY: usize = 512;
/// How long the catalog watcher waits on custody before checking its stop flag.
const CATALOG_WAIT: Duration = Duration::from_millis(250);

pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct Live {
    /// The incarnation of the Home every guard below watches.
    home_instance_id: u64,
    dirty: Arc<AtomicBool>,
    wake: Wake,
    _commits: Option<WorthQueryCommitWatchGuard>,
    tap: Option<TransactionTapGuard>,
    catalog: Option<CatalogWatcher>,
    pub errors: Vec<String>,
}

impl Live {
    /// Watches the Home's commits. The tap and the catalog watch open later,
    /// once a session shows it may read the whole product.
    pub fn attach<P: InstallableProgram>(home: &Home<P>, wake: Wake) -> Self {
        let dirty = Arc::new(AtomicBool::new(true));
        let mut errors = Vec::new();
        let commits = home
            .on_commit(waker(&dirty, &wake))
            .map_err(|denial| errors.push(format!("Commit watch: {denial:?}")))
            .ok();
        let home_instance_id = home.diagnostics().home_instance_id();
        Self { home_instance_id, dirty, wake, _commits: commits, tap: None, catalog: None, errors }
    }

    /// Whether every guard watches `home`, not an earlier or another Home.
    pub fn watches<P: InstallableProgram>(&self, home: &Home<P>) -> bool {
        self.home_instance_id == home.diagnostics().home_instance_id()
    }

    /// The app's wake, to carry over when the dock re-attaches.
    pub fn wake(&self) -> Wake {
        Arc::clone(&self.wake)
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    /// Clears the dirty mark before a capture; a commit during it marks again.
    pub fn take_dirty(&self) {
        self.dirty.store(false, Ordering::Release);
    }

    pub fn tap(&self) -> Option<&TransactionTapGuard> {
        self.tap.as_ref()
    }

    /// Opens the tap and catalog watch when `allowed`, drops them otherwise.
    pub fn gate<P: InstallableProgram>(
        &mut self,
        home: &Home<P>,
        session: &Session<'_, P>,
        allowed: bool,
    ) {
        if !allowed {
            return self.close_gated();
        }
        if self.tap.is_none() {
            self.tap = self.open_tap(home);
        }
        if self.catalog.is_none() {
            self.catalog = self.open_catalog(session);
        }
    }

    /// Drops the tap and the catalog watch, which only whole-product
    /// readers see through.
    pub fn close_gated(&mut self) {
        self.tap = None;
        self.catalog = None;
    }

    fn open_tap<P: InstallableProgram>(&mut self, home: &Home<P>) -> Option<TransactionTapGuard> {
        let opened = TransactionTapConfig::bounded(TAP_CAPACITY).and_then(|config| {
            let config = config.with_refusals();
            home.diagnostics().subscribe_transactions(config, waker(&self.dirty, &self.wake))
        });
        opened.map_err(|denial| self.errors.push(format!("Transaction tap: {denial:?}"))).ok()
    }

    fn open_catalog<P: InstallableProgram>(&mut self, session: &Session<'_, P>) -> Option<CatalogWatcher> {
        match session.branches().watch_catalog() {
            Ok(watch) => Some(CatalogWatcher::spawn(watch, waker(&self.dirty, &self.wake))),
            Err(denial) => {
                self.errors.push(format!("Branch catalog watch: {denial:?}"));
                None
            }
        }
    }
}

fn waker(dirty: &Arc<AtomicBool>, wake: &Wake) -> impl Fn() + Send + Sync + 'static {
    let (dirty, wake) = (Arc::clone(dirty), Arc::clone(wake));
    move || {
        dirty.store(true, Ordering::Release);
        wake();
    }
}

/// A thread blocked on the branch catalog's custody until a change settles.
/// `BranchCatalogWatch` offers no callback, so the wait lives here.
struct CatalogWatcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl CatalogWatcher {
    fn spawn(mut watch: BranchCatalogWatch, on_change: impl Fn() + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("worth-devtools-catalog".into())
            .spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    match watch.next_event(CATALOG_WAIT) {
                        Ok(Some(_)) => on_change(),
                        Ok(None) => {}
                        Err(_) => break,
                    }
                }
            })
            .ok();
        Self { stop, thread }
    }
}

impl Drop for CatalogWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

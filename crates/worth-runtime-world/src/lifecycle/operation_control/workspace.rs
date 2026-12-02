//! One-shot controls at the durable step and serving-root boundaries.
use super::RuntimeWorldOperationControlForTest;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

type RootObserver = Box<dyn FnOnce(u64) + Send>;

#[derive(Default)]
pub(super) struct WorkspaceControls {
    root_observer: Mutex<Option<RootObserver>>,
    stop_navigation: AtomicBool,
}

impl std::fmt::Debug for RuntimeWorldOperationControlForTest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeWorldOperationControlForTest")
            .finish_non_exhaustive()
    }
}

impl RuntimeWorldOperationControlForTest {
    /// Observe the selected commit as soon as the new serving root is installed.
    pub fn observe_root_installation_once_for_test(
        &self,
        observer: impl FnOnce(u64) + Send + 'static,
    ) {
        let mut slot = self.workspace.root_observer.lock().unwrap();
        assert!(slot.is_none());
        *slot = Some(Box::new(observer));
    }

    pub(crate) fn root_installed_for_test(&self, commit: u64) {
        let observer = self.workspace.root_observer.lock().unwrap().take();
        if let Some(observer) = observer {
            observer(commit);
        }
    }

    /// Leave the next acknowledged navigation for cold recovery to complete.
    pub fn stop_after_navigation_record_once_for_test(&self) {
        self.workspace
            .stop_navigation
            .store(true, Ordering::Release);
    }

    pub(crate) fn stop_after_navigation_record_for_test(&self) -> bool {
        self.workspace.stop_navigation.swap(false, Ordering::AcqRel)
    }
}

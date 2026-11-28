//! Receiver-owned fault probes live only as long as their guard.
use std::sync::{Arc, Mutex, OnceLock, Weak};

type Listener = dyn Fn() + Send + Sync;

/// The registry borrows the listener through a weak reference.
#[must_use = "retain the guard while observing cleanup"]
pub struct CleanupProbeForTest {
    _listener: Arc<Listener>,
}

#[derive(Default)]
pub(super) struct CleanupProbe(OnceLock<Mutex<Option<Weak<Listener>>>>);

impl CleanupProbe {
    pub(super) fn arm(&self, hook: impl Fn() + Send + Sync + 'static) -> CleanupProbeForTest {
        let listener: Arc<Listener> = Arc::new(hook);
        let mut slot = super::lock(self.0.get_or_init(Mutex::default));
        assert!(
            slot.as_ref().and_then(Weak::upgrade).is_none(),
            "a cleanup probe is already armed"
        );
        *slot = Some(Arc::downgrade(&listener));
        CleanupProbeForTest {
            _listener: listener,
        }
    }

    pub(super) fn notify(&self) {
        let listener = self
            .0
            .get()
            .and_then(|slot| super::lock(slot).as_ref().and_then(Weak::upgrade));
        if let Some(listener) = listener {
            listener();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cleanup_probe_is_receiver_owned_and_ends_on_unwind() {
        let own = CleanupProbe::default();
        let other = CleanupProbe::default();
        let unwind = std::panic::catch_unwind(|| {
            let _guard = own.arm(|| std::panic::panic_any("own cleanup"));
            assert!(std::panic::catch_unwind(|| other.notify()).is_ok());
            own.notify();
        })
        .unwrap_err();
        assert_eq!(unwind.downcast_ref::<&str>(), Some(&"own cleanup"));
        own.notify();
    }
}

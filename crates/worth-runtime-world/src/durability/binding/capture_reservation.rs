//! Reserve only the actual durable flights while acquiring the physical W root.
use super::*;

pub(crate) struct WorldCaptureReservation {
    binding: Arc<WorldDurableMediumBinding>,
}
impl WorldDurableMediumBinding {
    pub(crate) fn reserve_checkpoint_capture(
        self: &Arc<Self>,
    ) -> Result<WorldCaptureReservation, WorldDurableMediumDenial> {
        let mut gates = self
            .gates
            .try_lock()
            .map_err(|_| WorldDurableMediumDenial::PublicationBusy)?;
        if gates.capture_reserved || gates.home_binding_reserved {
            return Err(WorldDurableMediumDenial::PublicationBusy);
        }
        for flight in [&gates.branches, &gates.custody, &gates.occurrences] {
            if flight.in_caller {
                return Err(WorldDurableMediumDenial::PublicationBusy);
            }
            if flight.barrier.is_some() {
                return Err(WorldDurableMediumDenial::PublicationUnresolved);
            }
            if flight.follower_receipt_pending {
                return Err(WorldDurableMediumDenial::PublicationBusy);
            }
            if flight.subject.is_some() {
                return Err(WorldDurableMediumDenial::PublicationUnresolved);
            }
        }
        match self.medium.publication_task_posture() {
            super::super::WorldPublicationTaskPosture::Busy => {
                return Err(WorldDurableMediumDenial::PublicationBusy)
            }
            super::super::WorldPublicationTaskPosture::Unsettled => {
                return Err(WorldDurableMediumDenial::PublicationUnresolved)
            }
            super::super::WorldPublicationTaskPosture::Terminal => {}
        }
        gates.capture_reserved = true;
        Ok(WorldCaptureReservation {
            binding: self.clone(),
        })
    }

    /// The gates once no checkpoint capture holds its reservation, or after
    /// [`CAPTURE_WAIT_BACKSTOP`] with the reservation still held.
    ///
    /// A follower calls this while its commit holds the Home journal writer
    /// and the successor pin journal. The reservation covers only the medium's
    /// nonwaiting root capture, which waits on no lock a writer holds, so the
    /// capture always releases; the backstop only bounds a stalled capture.
    pub(super) fn await_capture_release(&self) -> std::sync::MutexGuard<'_, PublicationGates> {
        let mut gates = self.gates.lock().unwrap_or_else(|e| e.into_inner());
        if !gates.capture_reserved {
            return gates;
        }
        #[cfg(test)]
        {
            gates.capture_waiters += 1;
        }
        gates = self
            .capture_released
            .wait_timeout_while(gates, CAPTURE_WAIT_BACKSTOP, |gates| gates.capture_reserved)
            .unwrap_or_else(|e| e.into_inner())
            .0;
        #[cfg(test)]
        {
            gates.capture_waiters -= 1;
        }
        gates
    }
}

impl WorldDurableMediumBinding {
    /// Followers currently waiting out a checkpoint capture reservation.
    #[cfg(test)]
    pub(crate) fn capture_waiters(&self) -> usize {
        self.gates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capture_waiters
    }
}

/// The longest a follower waits out one checkpoint capture before refusing.
const CAPTURE_WAIT_BACKSTOP: std::time::Duration = std::time::Duration::from_secs(5);
impl Drop for WorldCaptureReservation {
    fn drop(&mut self) {
        self.binding
            .gates
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .capture_reserved = false;
        // A follower framing a commit waits out the capture, not refuses it.
        self.binding.capture_released.notify_all();
    }
}

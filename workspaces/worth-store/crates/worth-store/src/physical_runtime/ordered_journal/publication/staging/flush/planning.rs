//! Frame one complete WAL member.
use super::super::super::bundle::plan::PlannedBundle;
use super::*;
use crate::physical_runtime::stability::durable_pins::SuccessorRootPin;

impl ServingPhysicalRuntime {
    /// Plans `entries` as one bundle and appends it when its framed records
    /// fit one batch. `Err` returns the entries untouched: nothing happened.
    #[allow(clippy::type_complexity)]
    pub(super) fn publish_planned(
        &self,
        entries: impl IntoIterator<Item = (OrderedJournalName, OrderedJournalPublication)>,
        _writer: &AdmissionReservation,
        interruption: Interruption,
        pin: Option<Arc<SuccessorRootPin>>,
    ) -> Result<
        Result<OrderedJournalBundlePublished, Failure>,
        (
            Vec<(OrderedJournalName, OrderedJournalPublication)>,
            Failure,
        ),
    > {
        let mut bundle = self.ordered_journal_bundle();
        let mut refused = None;
        for (name, publication) in entries {
            if refused.is_some() {
                bundle.entries.push((name, publication));
                continue;
            }
            // Staging validates order and limits; on refusal keep the entry.
            if let Err(denial) = bundle.check_stage(name, &publication) {
                refused = Some(Failure::Staging(denial));
            }
            bundle.entries.push((name, publication));
        }
        if let Some(failure) = refused.or_else(|| bundle.refuse_unresolved().err()) {
            return Err((bundle.into_entries(), failure));
        }
        let deadline = match bundle.deadline() {
            Ok(deadline) => deadline,
            Err(failure) => return Err((bundle.into_entries(), failure)),
        };
        match bundle.plan(deadline) {
            Ok(PlannedBundle::Durable(published)) if pin.is_none() => Ok(Ok(published)),
            Ok(PlannedBundle::Durable(_)) => Err((
                bundle.into_entries(),
                Failure::FollowerRefused {
                    detail: "A successor pin requires a fresh WAL member".to_owned(),
                },
            )),
            Ok(PlannedBundle::Append(planned))
                if planned.record_bytes <= self.ordered_journal_batch_bytes() =>
            {
                Ok(bundle.execute_planned_with_pin(
                    planned.append,
                    &planned.receipts,
                    planned.heads,
                    interruption,
                    pin,
                ))
            }
            Ok(PlannedBundle::Append(planned)) => {
                let failure = Failure::Batch(
                    crate::physical_runtime::RecordAppendDenial::BatchByteLimitExceeded {
                        required_bytes: planned.record_bytes,
                        maximum_bytes: self.ordered_journal_batch_bytes(),
                    },
                );
                Err((bundle.into_entries(), failure))
            }
            Err(failure) => Err((bundle.into_entries(), failure)),
        }
    }
}

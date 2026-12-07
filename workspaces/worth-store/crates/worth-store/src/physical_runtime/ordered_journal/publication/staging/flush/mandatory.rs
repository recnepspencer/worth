//! Publish a lead with all required entries in a single WAL member.
use super::*;
use crate::physical_runtime::stability::durable_pins::SuccessorRootPin;

impl ServingPhysicalRuntime {
    pub(super) fn publish_mandatory_bundle(
        &self,
        staged: Vec<StagedJournalEntry>,
        tail: Vec<(OrderedJournalName, OrderedJournalPublication)>,
        pin: Option<Arc<SuccessorRootPin>>,
        mandatory_follower: bool,
        writer: &AdmissionReservation,
        interruption: Interruption,
        settle: impl Fn(OrderedJournalFollowerFate),
    ) -> Result<OrderedJournalPublished, Failure> {
        let journal = tail[0].0;
        let cells: Vec<_> = staged.iter().map(|entry| entry.cell.clone()).collect();
        let entries = staged
            .into_iter()
            .map(|entry| (entry.journal, entry.publication))
            .chain(tail);
        match self.publish_planned(entries, writer, interruption, pin) {
            Ok(Ok(published)) => {
                let (prefix, lead_and_followers) = published.entries().split_at(cells.len());
                for (cell, (_, receipt)) in cells.iter().zip(prefix) {
                    set(cell, OrderedJournalStagedFate::Committed(receipt.entry()));
                }
                Ok(self.settle_tail(lead_and_followers, journal, &settle))
            }
            Ok(Err(failure)) => {
                let fate = failed_fate(&failure);
                for cell in &cells {
                    set(cell, fate);
                }
                settle(if failure.proven_no_effect() {
                    OrderedJournalFollowerFate::ProvenNoEffect
                } else {
                    OrderedJournalFollowerFate::Unresolved
                });
                Err(failure)
            }
            Err((returned, failure)) => {
                self.restore_staged(
                    cells
                        .into_iter()
                        .zip(returned)
                        .map(|(cell, (journal, publication))| StagedJournalEntry {
                            cell,
                            journal,
                            publication,
                        })
                        .collect(),
                );
                settle(OrderedJournalFollowerFate::ProvenNoEffect);
                if mandatory_follower && matches!(failure, Failure::Staging(_) | Failure::Batch(_))
                {
                    return Err(Failure::FollowerRefused {
                        detail: format!("Mandatory ordered journal bundle refused: {failure:?}"),
                    });
                }
                Err(failure)
            }
        }
    }
}

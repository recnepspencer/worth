//! Settle a gesture on the catalog branch that owns its fork base.
use super::*;
use crate::application_home::diagnostics::{SettledHead, TransactionKind, WorkLedgerSummary};
use crate::application_home::gesture_authorization::admit_personal_parent;
use worth_proof::ReferenceMoveAbilities;
use worth_query_execution::facade::application_home_integration::{
    select_workspace_gesture, with_workspace_branch_custody,
};

type Denial = WorthQueryPreviewAdoptDenial;

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    pub(super) fn settle_named_gesture(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        preview: &mut WorthQueryPreviewFork<'_, Schema>,
        admit: impl FnOnce(&WorthQueryAdvancementPhase<'_>) -> Result<(), SessionWorkspaceDenial>,
        mode: &PreviewAdoption<'_>,
    ) -> Result<(SettledPreview, BridgeLivePublicationWakes), Box<Denial>> {
        let graph = self.graph_runtime();
        let expected = preview.expected_source();
        let parent_branch = expected.product_branch();
        let fork = preview.selected_branch();
        let (holds, principal) = match mode {
            // A completed borrowed gesture is adopted by the Home operator.
            PreviewAdoption::Preview => (None, [0; 32]),
            PreviewAdoption::Gesture {
                holds, principal, ..
            } => (Some(*holds), *principal),
        };
        with_workspace_branch_custody(graph, parent_branch, || {
            let observe = |branch| {
                home_branch_observation(graph, branch).map_err(|cause| {
                    Box::new(Denial::Adoption(AdoptionDenial::HeadAdmission(cause)))
                })
            };
            let authority = observe(graph.current_world())?;
            admit(phase).map_err(Denial::Authorization)?;
            let parent = observe(parent_branch)?;
            if !expected.matches_observation(&parent) {
                return Err(Denial::Adoption(AdoptionDenial::HeadMoved).into());
            }
            admit_personal_parent(graph, &parent)
                .map_err(|denial| Denial::Authorization(*denial))?;
            if let Some(settled) =
                self.settle_unchanged_preview(phase, preview, holds, principal, Some(&authority))?
            {
                return Ok((settled, BridgeLivePublicationWakes::default()));
            }
            let scope =
                reference_move_scope(graph, &parent, &authority, ReferenceMoveKind::Navigate)
                    .map_err(|cause| {
                        Denial::Authorization(SessionWorkspaceDenial::Branch(cause.into()))
                    })?;
            // The parent was issued before its fork, matching the branch-turn
            // order used by serving adoption. Keep both exact until selection.
            let (moved, wakes) = with_workspace_branch_custody(graph, fork, || {
                let candidate = observe(fork)?;
                let decided = decide_reference_move(
                    graph,
                    ReferenceMoveDecision {
                        scope,
                        principal,
                        draft_digest: reference_move_digest([
                            &candidate.selected_commit().ordinal().to_le_bytes(),
                            preview.label().as_bytes(),
                        ]),
                        abilities: ReferenceMoveAbilities {
                            merge: true,
                            ..Default::default()
                        },
                    },
                );
                self.select_named_gesture(phase, parent, &candidate, &decided, preview.label())
            })?;
            // The move has committed. Close through the original fork owner so
            // retirement also releases the preview's retained source and any
            // pending owner cleanup remains discoverable.
            if let Some(holds) = holds {
                holds.release_all();
            }
            let closed = preview
                .expected
                .close_with_preview(phase, preview.handle.get_mut());
            let _ = self.owned.finish_branch_close(fork, closed);
            Ok((
                SettledPreview {
                    head: WorkspaceHeadReceipt {
                        branch: parent_branch,
                        commit: *moved.selected_commit(),
                    },
                    previous: None,
                    changed: true,
                    pending_cleanup: None,
                },
                wakes,
            ))
        })
    }

    fn select_named_gesture(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        parent: ProductBranchObservation,
        candidate: &ProductBranchObservation,
        decided: &worth_proof::AdmittedReferenceMove,
        label: &str,
    ) -> Result<(ProductBranchObservation, BridgeLivePublicationWakes), Box<Denial>> {
        let graph = self.graph_runtime();
        let branch = parent.lifecycle_incarnation().ordinal();
        let custody = self.environments.branch_custody();
        let execution = phase
            .checked_execution_request_for(graph.product_runtime())
            .map_err(Denial::Advancement)?;
        let observed_tip = custody
            .redo_tip(branch)
            .map_err(|cause| Denial::Authorization(SessionWorkspaceDenial::Branch(cause.into())))?;
        let (moved, wakes) =
            select_workspace_gesture(graph, phase, (parent, candidate), decided, label)
                .map_err(|cause| Denial::Adoption(AdoptionDenial::WorkspaceStep(cause)))?;
        if let Some(tip) = observed_tip {
            let _ = custody.release_observed_redo_tip(&execution, branch, tip);
        }
        if self.transaction_taps.is_active() {
            Self::record_head_transition(
                &self.transaction_taps,
                graph,
                TransactionKind::BranchOperation,
                "adopt_gesture",
                SettledHead::Reference(&moved),
                WorkLedgerSummary::default(),
            );
        }
        Ok((moved, wakes))
    }
}

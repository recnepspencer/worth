//! Settlement of a preview against its exact serving source.
use super::*;
use crate::application_home::branch_catalog::{reference_move_digest, BranchDenial};
use crate::application_home::owned_holds::OwnedRuntimeHolds;
use crate::session::WorkspaceHeadReceipt;
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};
use worth_query_execution::facade::{
    application_home_integration::{
        decide_reference_move, home_branch_observation, reference_move_scope,
    },
    product::{
        WorthQueryApplicationProductBranchCleanupFailure,
        WorthQueryApplicationProductBranchCloseDenial,
        WorthQueryExpectedProductBranchAdoptionDenial as AdoptionDenial,
    },
};

pub(crate) enum PreviewAdoption<'a> {
    Preview,
    Gesture,
    PinnedGesture {
        holds: &'a OwnedRuntimeHolds,
        principal: [u8; 32],
    },
}

pub(crate) struct SettledPreview {
    pub(crate) head: WorkspaceHeadReceipt,
    pub(crate) previous: Option<WorthQueryProductBranch>,
    pub(crate) pending_cleanup: Option<Box<WorthQueryApplicationProductBranchCleanupFailure>>,
}

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Atomically adopts a preview fork as the World's root if
    /// and only if the source head has not moved since the preview was forked.
    ///
    /// On success returns the previous active branch; subsequent
    /// [`Self::session`] calls target the adopted branch. Reopening a Directory
    /// Home starts on the acknowledged adopted branch. On refusal returns the
    /// preview fork intact alongside the exact adoption denial (check
    /// [`WorthQueryPreviewAdoptDenial::is_stale_head`]).
    pub fn adopt_preview<'home>(
        &'home self,
        preview: WorthQueryPreviewFork<'home, Schema>,
    ) -> Result<WorthQueryProductBranch, WorthQueryPreviewAdoptFailure<'home, Schema>> {
        let scope = fresh_preview_scope(self.graph_runtime().runtime_clock().admission_clock());
        self.adopt_preview_with_head(
            preview,
            &scope,
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            |_| Ok(()),
            PreviewAdoption::Preview,
        )
        .map(|settled| settled.previous.unwrap_or(settled.head.branch))
    }

    pub(crate) fn adopt_preview_with_head<'home>(
        &'home self,
        mut preview: WorthQueryPreviewFork<'home, Schema>,
        scope: &WorthQueryRequestScope,
        funding: worth_execution::ExecutionAllocationPolicy<'_, '_>,
        admit: impl FnOnce(&WorthQueryAdvancementPhase<'_>) -> Result<(), SessionWorkspaceDenial>,
        mode: PreviewAdoption<'_>,
    ) -> Result<SettledPreview, WorthQueryPreviewAdoptFailure<'home, Schema>> {
        if preview.mode == PreviewMode::ReadOverlay {
            return Err(WorthQueryPreviewAdoptFailure {
                preview,
                denial: WorthQueryPreviewAdoptDenial::ReadOverlay,
            });
        }
        let source = preview.expected_source().lifecycle_incarnation().ordinal();
        let observed_tip = self
            .environments
            .branch_custody()
            .redo_tip(source)
            .ok()
            .flatten();
        let graph = self.graph_runtime();
        let result = graph.with_funded_application_completion(scope, funding, |phase| {
            let _root_change = self.lock_root_change();
            admit(&phase).map_err(WorthQueryPreviewAdoptDenial::Authorization)?;
            if let PreviewAdoption::PinnedGesture { holds, principal } = mode
                && let Some(settled) = self
                    .settle_unchanged_preview(&phase, &mut preview, holds, principal)
                    .map_err(|denial| *denial)?
            {
                return Ok(settled);
            }
            let adopted = preview
                .expected
                .adopt_product_root(&phase, Some(preview.label()));
            if let Some(head) = adopted.adopted_head() {
                if let (Some(tip), Ok(execution)) = (
                    observed_tip,
                    phase.checked_execution_request_for(graph.product_runtime()),
                ) {
                    let _ = self
                        .environments
                        .branch_custody()
                        .release_observed_redo_tip(&execution, source, tip);
                }
                if self.transaction_taps.is_active() {
                    use crate::application_home::diagnostics::{
                        SettledHead, TransactionKind, WorkLedgerSummary,
                    };
                    Self::record_head_transition(
                        &self.transaction_taps,
                        graph,
                        TransactionKind::BranchOperation,
                        match mode {
                            PreviewAdoption::Preview => "adopt_preview",
                            _ => "adopt_gesture",
                        },
                        SettledHead::Reference(head),
                        WorkLedgerSummary::default(),
                    );
                }
            }
            adopted
                .into_outcome()
                .map(|(previous, commit)| SettledPreview {
                    head: WorkspaceHeadReceipt {
                        branch: preview.selected_branch(),
                        commit,
                    },
                    previous: Some(previous),
                    pending_cleanup: None,
                })
                .map_err(WorthQueryPreviewAdoptDenial::Adoption)
        });
        result
            .map_err(WorthQueryPreviewAdoptDenial::Advancement)
            .and_then(|adopted| adopted)
            .map_err(|denial| WorthQueryPreviewAdoptFailure { preview, denial })
    }

    fn settle_unchanged_preview(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        preview: &mut WorthQueryPreviewFork<'_, Schema>,
        holds: &OwnedRuntimeHolds,
        principal: [u8; 32],
    ) -> Result<Option<SettledPreview>, Box<WorthQueryPreviewAdoptDenial>> {
        let graph = self.graph_runtime();
        let expected = preview.expected_source();
        let branch = preview.selected_branch();
        let Some(initial_generation) = expected.reference_generation().get().checked_add(1) else {
            return Ok(None);
        };
        let observe = |branch| {
            home_branch_observation(graph, branch).map_err(|cause| {
                Box::new(WorthQueryPreviewAdoptDenial::Adoption(
                    AdoptionDenial::HeadAdmission(cause),
                ))
            })
        };
        let candidate = observe(branch)?;
        if candidate.reference_generation().get() != initial_generation {
            return Ok(None);
        }
        let parent = observe(expected.product_branch())?;
        if !expected.matches_observation(&parent) {
            return Err(WorthQueryPreviewAdoptDenial::Adoption(AdoptionDenial::HeadMoved).into());
        }
        // Adoption has already authorized deletion. Bind that authority to
        // the exact parent and unchanged candidate World will retire.
        let scope = reference_move_scope(graph, &candidate, &parent, ReferenceMoveKind::Retire)
            .map_err(|cause| {
                WorthQueryPreviewAdoptDenial::Authorization(SessionWorkspaceDenial::Branch(
                    BranchDenial::from(cause),
                ))
            })?;
        let admitted = decide_reference_move(
            graph,
            ReferenceMoveDecision {
                scope,
                draft_digest: reference_move_digest([candidate
                    .branch_identity()
                    .name()
                    .as_str()
                    .as_bytes()]),
                principal,
                abilities: Default::default(),
            },
        );
        drop((candidate, parent));
        let retired = graph
            .on_branch(branch)
            .close_admitted(phase, &admitted, || {
                if let Some(bridge) = preview.handle.get_mut() {
                    bridge.release_retained_source();
                }
                holds.release_all();
                self.owned.release_branch_holds(branch);
            });
        let pending_cleanup = match retired {
            Ok(_) => None,
            Err(WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending(cause)) => {
                Some(Box::new(cause))
            }
            Err(cause) => {
                return Err(WorthQueryPreviewAdoptDenial::RetireUnchanged(
                    WorthQueryPreviewDiscardDenial::Close(cause),
                )
                .into());
            }
        };
        Ok(Some(SettledPreview {
            head: WorkspaceHeadReceipt {
                branch: expected.product_branch(),
                commit: *expected.selected_commit(),
            },
            previous: None,
            pending_cleanup,
        }))
    }
}

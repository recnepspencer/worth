//! A real independent Signal owner contender against the installed World head.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::basis::WorthQueryProductBranch;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::{
    CompositePublicationIntent, ConsumedCompositePublication, RuntimeWorldPublicationOutcome,
    WorldDurablePublicationOutcome, WorldOpenAttemptOutcome,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Prepares an actual Signal-only World attempt from this admitted branch.
    /// The returned one-shot action represents the independent component owner,
    /// so it does not acquire Query's executable-package publication gate.
    /// It cannot replace a basis, install a definition or synthesize a receipt.
    #[doc(hidden)]
    pub fn prepare_signal_only_publication_for_test<'runtime>(
        &'runtime self,
        branch: WorthQueryProductBranch,
        request: &'runtime WorthQueryRequestScope,
    ) -> impl FnOnce() -> ConsumedCompositePublication + 'runtime {
        let selected = self
            .runtime
            .product_runtime
            .admit_product_occurrence(branch.occurrence())
            .expect("the contender starts from a genuinely admitted product");
        let binding = selected.publication_binding();
        let control = binding
            .request_control(request)
            .expect("the contender uses its installed clock");
        let publication = self.runtime.product_runtime.owner_ref().publication_port();
        let prepared = self
            .runtime
            .product_runtime
            .owner_ref()
            .owner_identity()
            .durable()
            .is_none()
            .then(|| {
                publication
                    .prepare_with_signal(
                        selected.observation().clone(),
                        CompositePublicationIntent::with_signal(None),
                        control.cancellation(),
                        control.deadline(),
                    )
                    .expect("the independent Signal owner prepares at the selected head")
            });
        move || {
            self.with_application_advancement(request, |phase| {
                let execution = phase
                    .execution_request_for(&self.runtime.product_runtime)
                    .expect("the contender uses this runtime's request execution");
                let Some(prepared) = prepared else {
                    let selected = self
                        .on_branch(branch)
                        .select(&phase)
                        .expect("the Directory Home selects its installed program");
                    let binding = selected.product().publication_binding();
                    let mut pending = publication
                        .prepare_query_publication_with_signal(
                            &execution,
                            binding.observation().clone(),
                            binding
                                .admitted_program_source()
                                .expect("the selected program admits publication"),
                            None,
                            control.cancellation(),
                            control.deadline(),
                        )
                        .expect("the Directory Home admits the Signal edit");
                    let opened = loop {
                        match pending.advance(&execution) {
                            WorldOpenAttemptOutcome::Opened(opened) => break opened,
                            WorldOpenAttemptOutcome::Pending(next) => {
                                execution
                                    .check_live()
                                    .expect("the durable open remains live");
                                pending = next;
                            }
                            other => panic!("the Directory Home opens its Signal edit: {other:?}"),
                        }
                    };
                    let prepared = opened.prepare_signal_only(&execution).unwrap();
                    let mut outcome = publication.execute_durable_with_signal(
                        execution,
                        prepared,
                        &mut (),
                        control.cancellation(),
                        |tx| {
                            tx.emit_event(());
                            Ok(())
                        },
                    );
                    return loop {
                        match outcome {
                            WorldDurablePublicationOutcome::Performed(performed) => {
                                break performed.consume()
                            }
                            WorldDurablePublicationOutcome::Pending(pending) => {
                                execution
                                    .check_live()
                                    .expect("the durable Signal edit remains live");
                                outcome = pending.advance(&execution);
                            }
                            other => {
                                panic!("the Directory Home commits its Signal edit: {other:?}")
                            }
                        }
                    };
                };
                let outcome = publication.execute_with_signal(
                    execution,
                    prepared,
                    &mut (),
                    control.cancellation(),
                    |_| Ok(()),
                );
                let RuntimeWorldPublicationOutcome::Performed(performed) = outcome else {
                    panic!("the independent Signal contender must win: {outcome:?}")
                };
                performed.consume()
            })
            .expect("the contender's original request remains admitted")
        }
    }
}

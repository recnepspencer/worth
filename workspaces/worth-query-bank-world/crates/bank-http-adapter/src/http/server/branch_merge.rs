//! Branch merges run on the native custody worker that owns the ledger, under
//! the request's deadline; an answer the deadline outruns is unknown.
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::oneshot;
use worth_query_host::facade::admission::authenticated_principal::WorthQueryCancellationSource;
use worth_query_host::facade::branches::BranchName;

use super::super::protocol::{BankHttpBranchMergeOutcome, BankHttpCredential};
use super::authentication::BankHttpApplicationAuthenticator;

mod execution;
mod route;
pub(super) use route::merge_branch;

pub(super) struct AdmittedBankHttpBranchMerge {
    pub(super) request_id: String,
    pub(super) credential: BankHttpCredential,
    pub(super) source: BranchName,
    pub(super) deadline: Instant,
}

type Submit = dyn Fn(
        AdmittedBankHttpBranchMerge,
        WorthQueryCancellationSource,
        oneshot::Sender<BankHttpBranchMergeOutcome>,
    ) + Send
    + Sync;

#[derive(Clone)]
pub(super) struct BankHttpBranchExecutor {
    submit: Arc<Submit>,
}

impl BankHttpBranchExecutor {
    pub(super) fn start<A: BankHttpApplicationAuthenticator>(
        application: Arc<A>,
        mutations: super::mutation_executor::BankHttpMutationContinuation,
    ) -> Self {
        let submit = move |request: AdmittedBankHttpBranchMerge, cancellation, response| {
            let application = Arc::clone(&application);
            let id = request.request_id.clone();
            let denied_id = id.clone();
            mutations.submit_native(
                id,
                super::native_route::job(
                    move || async move {
                        execution::execute(application.as_ref(), request, cancellation)
                            .await
                            .into()
                    },
                    move |kind| BankHttpBranchMergeOutcome::Denied {
                        request_id: Some(denied_id),
                        denial: super::mutation_refusal::denial(kind),
                    },
                    response,
                ),
            );
        };
        Self {
            submit: Arc::new(submit),
        }
    }

    pub(super) async fn merge(
        &self,
        request: AdmittedBankHttpBranchMerge,
    ) -> BankHttpBranchMergeOutcome {
        let request_id = request.request_id.clone();
        let deadline = request.deadline;
        let cancellation = WorthQueryCancellationSource::new();
        let cancel_on_drop = CancelOnDrop(cancellation.clone());
        let (response, receiver) = oneshot::channel();
        let answered = tokio::time::timeout_at(deadline.into(), receiver);
        tokio::pin!(answered);
        // Cancellation precedes disposal of the answer in every edition.
        let _cancel = cancel_on_drop;
        (self.submit)(request, cancellation, response);
        match answered.await {
            Ok(Ok(outcome)) => outcome,
            _ => BankHttpBranchMergeOutcome::OutcomeUnknown { request_id },
        }
    }
}

struct CancelOnDrop(WorthQueryCancellationSource);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

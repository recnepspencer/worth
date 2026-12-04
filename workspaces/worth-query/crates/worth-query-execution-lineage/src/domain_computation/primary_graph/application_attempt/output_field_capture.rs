//! Original postcommit capture failure custody, distinct from absent Native evidence.
use worth_query_execution_runtime::facade::StoreDenial;
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OutputFieldCaptureFailure {
    Rebase {
        reason: super::super::provider::RebaseVerificationReason,
        own_effect: super::super::provider::OwnEffectOnReads,
    },
    Retention(StoreDenial),
}

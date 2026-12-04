//! Original postcommit capture failure custody, distinct from absent Native evidence.
use worth_query_execution_contracts::facade::StoreDenial;
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OutputFieldCaptureFailure {
    Rebase {
        reason: super::super::application_attempt::fact::postcommit_currentness::RebaseVerificationReason,
        own_effect: super::super::application_attempt::fact::postcommit_currentness::OwnEffectOnReads,
    },
    Retention(StoreDenial),
}

//! Native read causes retained at the application attempt boundary.
use super::{
    AttemptDenialCause, AttemptDenialMeaning, WorthQueryApplicationAttemptDenial,
    WorthQueryApplicationAttemptDenialKind,
};
impl From<worth_relational::facade::transactions::RelationalExecutionDenialCause>
    for WorthQueryApplicationAttemptDenial
{
    fn from(cause: worth_relational::facade::transactions::RelationalExecutionDenialCause) -> Self {
        Self::relational_read_stopped(cause, "field observation")
    }
}
impl WorthQueryApplicationAttemptDenial {
    pub fn native_storage_unavailable(
        cause: worth_relational::facade::storage::RelationalStorageUnavailable,
        subject: &str,
    ) -> Self {
        Self {
            subject: subject.to_owned(),
            meaning: AttemptDenialMeaning::NativeStorage(cause),
        }
    }

    pub fn storage_unavailable(
        &self,
    ) -> Option<&worth_relational::facade::storage::RelationalStorageUnavailable> {
        match &self.meaning {
            AttemptDenialMeaning::NativeStorage(cause)
            | AttemptDenialMeaning::NativeExecution(worth_relational::facade::transactions::RelationalExecutionDenialCause::StorageUnavailable(cause))
            | AttemptDenialMeaning::Authored {
                kind: WorthQueryApplicationAttemptDenialKind::ExecutionRequest(
                    worth_query_execution_contracts::facade::WorthQueryProviderSessionDenialKind::StorageUnavailable(cause),
                ), ..
            } => Some(cause),
            _ => None,
        }
    }

    pub fn relational_read_stopped(
        cause: worth_relational::facade::transactions::RelationalExecutionDenialCause,
        subject: &str,
    ) -> Self {
        Self {
            subject: subject.to_owned(),
            meaning: AttemptDenialMeaning::NativeExecution(cause),
        }
    }

    pub fn principal_read_stopped(
        stop: worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenial,
        subject: &str,
    ) -> Self {
        use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenialKind as Principal;
        let kind = match stop.kind() {
            Principal::Stopped(Err(
                worth_query_execution_contracts::facade::WorthQueryProviderSessionControlStopKind::Cancelled,
            )) => WorthQueryApplicationAttemptDenialKind::Cancelled,
            Principal::Stopped(Err(
                worth_query_execution_contracts::facade::WorthQueryProviderSessionControlStopKind::TimedOut,
            )) => WorthQueryApplicationAttemptDenialKind::DeadlineExceeded,
            Principal::Stopped(Ok(kind)) => {
                WorthQueryApplicationAttemptDenialKind::ExecutionRequest(kind)
            }
            Principal::Refused(_) => {
                WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact
            }
        };
        Self::new(kind, subject)
    }
    pub fn request_read_stopped(stop: worth_execution::MapKernelStop, subject: &str) -> Self {
        Self::query_read_denial(
            worth_relational::facade::runtime::QueryReadExecutionStop::Request(
                worth_execution::WorkCeilingDenial::Stopped(stop),
            ),
            subject,
        )
    }

    pub fn query_read_denial(
        stop: worth_relational::facade::runtime::QueryReadExecutionStop,
        subject: &str,
    ) -> Self {
        use worth_query_execution_contracts::facade::WorthQueryProviderSessionControlStopKind as Control;
        use WorthQueryApplicationAttemptDenialKind as Kind;
        let kind = match worth_query_execution_contracts::facade::query_read_execution_kind(&stop) {
            Ok(Some(kind)) => Kind::ExecutionRequest(kind),
            Ok(None) => Kind::MissingAuthoritativeFact,
            Err(Control::Cancelled) => Kind::Cancelled,
            Err(Control::TimedOut) => Kind::DeadlineExceeded,
        };
        Self::from_cause(
            kind,
            subject.to_owned(),
            AttemptDenialCause::NativeQueryRead(Box::new(stop)),
        )
    }
}

pub(super) fn relational_read_kind(
    cause: worth_relational::facade::transactions::RelationalExecutionDenialCause,
) -> WorthQueryApplicationAttemptDenialKind {
    if matches!(
        cause,
        worth_relational::facade::transactions::RelationalExecutionDenialCause::Content(
            worth_relational::facade::content::RelationalContentRejection::ContentIdentityConflict
        )
    ) {
        return WorthQueryApplicationAttemptDenialKind::ContentInconsistency;
    }
    use worth_query_execution_contracts::facade::WorthQueryProviderSessionControlStopKind as Control;
    match worth_query_execution_contracts::facade::relational_execution_kind(cause, None) {
        Ok(kind) => WorthQueryApplicationAttemptDenialKind::ExecutionRequest(kind),
        Err(Control::Cancelled) => WorthQueryApplicationAttemptDenialKind::Cancelled,
        Err(Control::TimedOut) => WorthQueryApplicationAttemptDenialKind::DeadlineExceeded,
    }
}

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_contracts::facade::StoreDenial;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

pub fn check_request_live(
    request: &WorthQueryRequestScope,
    subject: &str,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    if let Some(stop) = request.interruption() {
        return Err(StoreDenial::RequestInterruption(stop).into_attempt_denial(subject));
    }
    Ok(())
}

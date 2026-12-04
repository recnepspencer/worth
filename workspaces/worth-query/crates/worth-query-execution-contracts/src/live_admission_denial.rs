use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

#[derive(Debug)]
pub enum WorthQueryLiveAdmissionDenial {
    Execution(Cause),
    Unavailable(&'static str),
}

impl From<&'static str> for WorthQueryLiveAdmissionDenial {
    fn from(detail: &'static str) -> Self {
        Self::Unavailable(detail)
    }
}
impl From<Cause> for WorthQueryLiveAdmissionDenial {
    fn from(cause: Cause) -> Self {
        Self::Execution(cause)
    }
}

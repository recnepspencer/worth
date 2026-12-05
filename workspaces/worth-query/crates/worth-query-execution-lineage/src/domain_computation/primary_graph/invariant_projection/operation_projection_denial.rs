use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

/// Why an invariant projection for an admitted operation was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryOperationProjectionDenialKind {
    /// The admission does not authorize this projection; the full denial is
    /// attached.
    Authorization(WorthQueryOperationAuthorizationDenialKind),
    /// The projection snapshot could not be taken.
    InvariantAdmission(crate::domain_computation::primary_graph::invariant_projection::admission_denial::WorthQueryInvariantProjectionDenialKind),
    /// The projection exceeded the operation's projection work budget.
    WorkBudgetExceeded,
}

/// Refusal to run an invariant projection for an admitted operation. No output
/// or snapshot is returned.
///
/// [`Self::kind`] says why; for authorization causes,
/// [`Self::authorization_denial`] carries the full denial.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryOperationProjectionDenial {
    kind: WorthQueryOperationProjectionDenialKind,
    authorization_denial: Option<Box<WorthQueryOperationAuthorizationDenial>>,
    subject: String,
    invariant_denial: Option<Box<super::WorthQueryInvariantProjectionDenial>>,
}

impl WorthQueryOperationProjectionDenial {
    pub fn from_invariant(
        denial: super::WorthQueryInvariantProjectionDenial,
        subject: impl Into<String>,
    ) -> Self {
        let kind = match denial.kind() {
            crate::domain_computation::primary_graph::invariant_projection::admission_denial::WorthQueryInvariantProjectionDenialKind::WorkBudgetExceeded => {
                WorthQueryOperationProjectionDenialKind::WorkBudgetExceeded
            }
            kind => WorthQueryOperationProjectionDenialKind::InvariantAdmission(kind),
        };
        Self {
            kind,
            authorization_denial: None,
            subject: subject.into(),
            invariant_denial: Some(Box::new(denial)),
        }
    }

    pub fn invariant_denial(&self) -> Option<&super::WorthQueryInvariantProjectionDenial> {
        self.invariant_denial.as_deref()
    }
    pub fn allocation_denial(&self) -> Option<&worth_execution::ExecutionAllocationDenial> {
        self.invariant_denial
            .as_deref()
            .and_then(super::WorthQueryInvariantProjectionDenial::allocation_denial)
    }
    pub const fn kind(&self) -> WorthQueryOperationProjectionDenialKind {
        self.kind
    }

    /// Actual reader work before refusal; absent when no reader executed.
    pub const fn projection_work(&self) -> Option<super::WorthQueryInvariantProjectionWork> {
        // The boxed invariant cause owns the work evidence; no inline copy is retained.
        match &self.invariant_denial {
            Some(denial) => denial.projection_work(),
            None => None,
        }
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub fn authorization_denial(&self) -> Option<&WorthQueryOperationAuthorizationDenial> {
        self.authorization_denial.as_deref()
    }

    pub fn into_authorization_denial(self) -> Option<WorthQueryOperationAuthorizationDenial> {
        self.authorization_denial.map(|denial| *denial)
    }
}

impl From<WorthQueryOperationAuthorizationDenial> for WorthQueryOperationProjectionDenial {
    fn from(denial: WorthQueryOperationAuthorizationDenial) -> Self {
        Self {
            kind: WorthQueryOperationProjectionDenialKind::Authorization(denial.kind()),
            subject: denial.subject().to_string(),
            authorization_denial: Some(Box::new(denial)),
            invariant_denial: None,
        }
    }
}

impl std::fmt::Display for WorthQueryOperationProjectionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "application operation projection denied: {:?} ({})",
            self.kind, self.subject
        )
    }
}

impl std::error::Error for WorthQueryOperationProjectionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Some(cause) = self.authorization_denial() {
            return Some(cause);
        }
        self.invariant_denial()
            .map(|cause| cause as &(dyn std::error::Error + 'static))
    }
}

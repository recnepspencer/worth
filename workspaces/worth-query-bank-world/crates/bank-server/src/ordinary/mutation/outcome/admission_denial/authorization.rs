pub use worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationDenialKind;
use worth_query_host::facade::{
    primary_graph::WorthQueryOperationAuthorizationDenial, DenialClass, Disposition, ReportCode,
    Reportable,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BankAuthorizationDenial {
    kind: WorthQueryOperationAuthorizationDenialKind,
    contributing_cause_count: usize,
}

impl BankAuthorizationDenial {
    pub const fn kind(self) -> WorthQueryOperationAuthorizationDenialKind {
        self.kind
    }

    pub fn code(self) -> &'static str {
        let code = self.kind.report_code().as_str();
        code.strip_prefix("query.authorization.").unwrap_or(code)
    }

    pub const fn contributing_cause_count(self) -> usize {
        self.contributing_cause_count
    }

    pub(crate) fn from_query(denial: WorthQueryOperationAuthorizationDenial) -> Self {
        Self::from_kind(denial.kind(), denial.causes().len())
    }

    pub(crate) const fn from_kind(
        kind: WorthQueryOperationAuthorizationDenialKind,
        contributing_cause_count: usize,
    ) -> Self {
        Self {
            kind,
            contributing_cause_count,
        }
    }
}

impl std::fmt::Display for BankAuthorizationDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for BankAuthorizationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.kind)
    }
}

impl Reportable for BankAuthorizationDenial {
    fn denial_class(&self) -> DenialClass {
        self.kind.denial_class()
    }

    fn disposition(&self) -> Disposition {
        self.kind.disposition()
    }

    fn report_code(&self) -> ReportCode {
        self.kind.report_code()
    }

    fn diagnostic_summary(&self) -> &'static str {
        self.kind.diagnostic_summary()
    }

    fn report_parts(&self) -> (DenialClass, Disposition, ReportCode, &'static str) {
        self.kind.report_parts()
    }
}

#[cfg(test)]
mod request_stop_tests;

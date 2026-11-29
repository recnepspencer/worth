//! A failed funded transition retains Bank custody and the exact native refusal.
use super::BankCommitRecoveryHandle;
use crate::{WorthQueryRecoveryHandleDenial, WorthQueryRecoveryHandleDenialKind};
use worth_query_host::facade::{DenialClass, Disposition, ReportCode, Reportable};
#[derive(Debug)]
pub struct BankRecoveryTransitionDenial {
    query: worth_query_host::facade::primary_graph::WorthQueryRecoveryTransitionDenial,
}
impl BankRecoveryTransitionDenial {
    pub(crate) fn from_query(
        query: worth_query_host::facade::primary_graph::WorthQueryRecoveryTransitionDenial,
    ) -> Self {
        Self { query }
    }
    pub fn kind(&self) -> WorthQueryRecoveryHandleDenialKind {
        self.query.denial().kind()
    }
    pub fn source(
        &self,
    ) -> &worth_query_host::facade::primary_graph::WorthQueryRecoveryHandleDenial {
        self.query.denial()
    }
    pub fn into_parts(
        self,
    ) -> (
        WorthQueryRecoveryHandleDenial,
        Option<BankCommitRecoveryHandle>,
    ) {
        let (denial, handle) = self.query.into_parts();
        (
            denial,
            handle.map(|query| BankCommitRecoveryHandle { query }),
        )
    }
}

impl std::fmt::Display for BankRecoveryTransitionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.query.denial().fmt(formatter)
    }
}

impl std::error::Error for BankRecoveryTransitionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.query.denial())
    }
}

impl Reportable for BankRecoveryTransitionDenial {
    fn denial_class(&self) -> DenialClass {
        self.query.denial().denial_class()
    }

    fn disposition(&self) -> Disposition {
        self.query.denial().disposition()
    }

    fn report_code(&self) -> ReportCode {
        self.query.denial().report_code()
    }

    fn diagnostic_summary(&self) -> &'static str {
        self.query.denial().diagnostic_summary()
    }

    fn report_parts(&self) -> (DenialClass, Disposition, ReportCode, &'static str) {
        self.query.denial().report_parts()
    }
}

use std::{error::Error, fmt, sync::Arc};

use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable};

use super::{BridgeTypedError, BridgeWritebackErrorKind};

/// A Bridge writeback refusal with the original authority denial, when present.
#[derive(Debug)]
pub struct BridgeWritebackError {
    error: BridgeTypedError<BridgeWritebackErrorKind>,
    authority_denial: Option<Box<dyn Reportable + Send>>,
}

impl BridgeWritebackError {
    pub fn new(kind: BridgeWritebackErrorKind, message: impl Into<Arc<str>>) -> Self {
        Self {
            error: BridgeTypedError::new(kind, message),
            authority_denial: None,
        }
    }

    pub fn from_authority_denial(
        kind: BridgeWritebackErrorKind,
        cause: impl Reportable + Send,
    ) -> Self {
        Self {
            error: BridgeTypedError::new(
                kind,
                "The truth writeback authority refused the request.",
            ),
            authority_denial: Some(Box::new(cause)),
        }
    }

    pub fn kind(&self) -> BridgeWritebackErrorKind {
        self.error.kind()
    }

    pub fn authority_denial(&self) -> Option<&(dyn Reportable + Send)> {
        self.authority_denial.as_deref()
    }
}

impl fmt::Display for BridgeWritebackError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.error, formatter)
    }
}

impl Error for BridgeWritebackError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.authority_denial().map(|cause| cause as &dyn Error)
    }
}

impl Reportable for BridgeWritebackError {
    fn denial_class(&self) -> DenialClass {
        self.error.denial_class()
    }

    fn disposition(&self) -> Disposition {
        self.error.disposition()
    }

    fn report_code(&self) -> ReportCode {
        self.error.report_code()
    }

    fn diagnostic_summary(&self) -> &'static str {
        self.error.diagnostic_summary()
    }

    fn forensic_source_detail(&self, source: &(dyn Error + 'static)) -> Option<String> {
        let cause = self.authority_denial()?;
        if std::ptr::addr_eq(source, cause as &dyn Error) {
            Some(cause.report_code().as_str().to_owned())
        } else {
            cause.forensic_source_detail(source)
        }
    }
}

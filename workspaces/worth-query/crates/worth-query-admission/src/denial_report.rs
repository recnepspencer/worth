//! Wiring for Query's static, audience-safe boundary reports.

#[doc(hidden)]
pub use worth_execution::report;

#[doc(hidden)]
#[macro_export]
macro_rules! query_denial_report {
    (impl [$($bound:tt)*] $error:ty, $name:ident => $description:expr) => {
        impl<$($bound)*> $error {
            pub(crate) fn report_description(&self) -> $crate::integration::denial_report::DenialDescription {
                let $name = self;
                $description
            }
        }

        impl<$($bound)*> std::fmt::Display for $error {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.report_description().summary())
            }
        }

        impl<$($bound)*> $crate::integration::denial_report::report::Reportable for $error {
            fn denial_class(&self) -> $crate::integration::denial_report::report::DenialClass {
                self.report_description().class()
            }

            fn disposition(&self) -> $crate::integration::denial_report::report::Disposition {
                self.report_description().disposition()
            }

            fn report_code(&self) -> $crate::integration::denial_report::report::ReportCode {
                self.report_description().code()
            }

            fn diagnostic_summary(&self) -> &'static str {
                self.report_description().summary()
            }
        }
    };
    ($error:ty, $name:ident => $description:expr) => {
        $crate::query_denial_report!(impl [] $error, $name => $description);
    };
    ($error:ty, $code:literal, $class:ident, $summary:literal $(,)?) => {
        $crate::query_denial_report!($error, _denial => $crate::query_denial_description!(
            $code, $class, $summary
        ));
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! query_denial_description {
    (@code $code:literal) => {
        const {
            match $crate::integration::denial_report::report::ReportCode::new($code) {
                Ok(code) => code,
                Err(_) => panic!("invalid Query report code"),
            }
        }
    };
    ($code:literal, from $cause:expr, $summary:literal $(,)?) => {
        $crate::integration::denial_report::DenialDescription::from_cause(
            $crate::query_denial_description!(@code $code),
            $summary,
            $cause,
        )
    };
    ($code:literal, $class:ident, $summary:literal $(,)?) => {
        $crate::integration::denial_report::DenialDescription::new(
            $crate::query_denial_description!(@code $code),
            $crate::integration::denial_report::report::DenialClass::$class,
            $summary,
        )
    };
}

use report::{DenialClass, Disposition, ReportCode};

#[doc(hidden)]
pub struct DenialDescription {
    code: ReportCode,
    class: DenialClass,
    summary: &'static str,
    disposition: Disposition,
}

impl DenialDescription {
    pub const fn new(code: ReportCode, class: DenialClass, summary: &'static str) -> Self {
        let disposition = match class {
            DenialClass::InvalidInput => Disposition::CorrectInput,
            DenialClass::Authorization => Disposition::Reauthorize,
            DenialClass::Defect | DenialClass::Indeterminate => Disposition::Escalate,
            _ => Disposition::Final,
        };
        Self {
            code,
            class,
            summary,
            disposition,
        }
    }

    pub const fn with_disposition(mut self, disposition: Disposition) -> Self {
        self.disposition = disposition;
        self
    }

    pub fn from_cause(
        code: ReportCode,
        summary: &'static str,
        cause: &dyn report::Reportable,
    ) -> Self {
        Self::new(code, cause.denial_class(), summary).with_disposition(cause.disposition())
    }

    pub const fn code(&self) -> ReportCode {
        self.code
    }

    pub const fn class(&self) -> DenialClass {
        self.class
    }

    pub const fn summary(&self) -> &'static str {
        self.summary
    }

    pub const fn disposition(&self) -> Disposition {
        self.disposition
    }
}

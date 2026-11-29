//! Program output refusals project the denial while retaining their original custody.
use super::*;
use std::{error::Error, fmt};
use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable};

macro_rules! custody_report {
    ($refused:ident) => {
        impl<S, P, R> fmt::Debug for $refused<S, P, R>
        where
            S: ApplicationSchema + 'static,
            P: ApplicationProgramDefinition<S>,
            R: ApplicationOutputGraphShape<S> + ApplicationFixedOutputRoot,
            Connection<S, R>: WorthQueryApplicationRequiredOutputConnection<S>,
        {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($refused))
                    .field("denial", self.denial())
                    .finish_non_exhaustive()
            }
        }

        impl<S, P, R> fmt::Display for $refused<S, P, R>
        where
            S: ApplicationSchema + 'static,
            P: ApplicationProgramDefinition<S>,
            R: ApplicationOutputGraphShape<S> + ApplicationFixedOutputRoot,
            Connection<S, R>: WorthQueryApplicationRequiredOutputConnection<S>,
        {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(self.denial(), f)
            }
        }

        impl<S, P, R> Error for $refused<S, P, R>
        where
            S: ApplicationSchema + 'static,
            P: ApplicationProgramDefinition<S>,
            R: ApplicationOutputGraphShape<S> + ApplicationFixedOutputRoot,
            Connection<S, R>: WorthQueryApplicationRequiredOutputConnection<S>,
        {
            fn source(&self) -> Option<&(dyn Error + 'static)> {
                Some(self.denial())
            }
        }

        impl<S, P, R> Reportable for $refused<S, P, R>
        where
            S: ApplicationSchema + 'static,
            P: ApplicationProgramDefinition<S>,
            R: ApplicationOutputGraphShape<S> + ApplicationFixedOutputRoot,
            Connection<S, R>: WorthQueryApplicationRequiredOutputConnection<S>,
            Self: 'static,
        {
            fn denial_class(&self) -> DenialClass {
                self.denial().denial_class()
            }

            fn disposition(&self) -> Disposition {
                self.denial().disposition()
            }

            fn report_code(&self) -> ReportCode {
                self.denial().report_code()
            }

            fn diagnostic_summary(&self) -> &'static str {
                self.denial().diagnostic_summary()
            }

            fn report_parts(&self) -> (DenialClass, Disposition, ReportCode, &'static str) {
                self.denial().report_parts()
            }
        }
    };
}

custody_report!(WorthQueryProgramOutputConstructionRefusal);
custody_report!(WorthQueryProgramOutputCloseRefusal);
custody_report!(WorthQueryProgramOutputDeliveryCloseRefusal);

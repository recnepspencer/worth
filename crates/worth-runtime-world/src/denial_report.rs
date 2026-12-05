//! Static, audience-safe descriptions and typed causes for World denials.

// The owner supplies a static description and optionally borrows the original
// source. Inheriting posture does not inherit text or forensic disclosure.
macro_rules! world_denial_report {
    ($ty:ty, $domain:literal, {
        $($(#[$attribute:meta])* $pattern:pat => ($code:literal, $summary:literal, $posture:tt $(; $source:expr)?)),+ $(,)?
    }) => {
        impl $ty {
            #[allow(unused_variables, reason = "source bindings are used only in Error::source")]
            fn report_description(&self) -> $crate::denial_report::WorldDenialDescription {
                match self {
                    $($(#[$attribute])* $pattern => {
                        let (class, disposition) =
                            $crate::denial_report::world_denial_report!(@posture $posture);
                        $crate::denial_report::WorldDenialDescription {
                            code: const {
                                match worth_execution::report::ReportCode::new(
                                    concat!("world.", $domain, ".", $code)
                                ) {
                                    Ok(code) => code,
                                    Err(_) => panic!("invalid World report code"),
                                }
                            },
                            class,
                            disposition,
                            summary: $summary,
                        }
                    }),+
                }
            }
        }

        impl std::fmt::Display for $ty {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.report_description().summary)
            }
        }

        impl std::error::Error for $ty {
            #[allow(unused_variables, reason = "classification can use additional pattern bindings")]
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                match self {
                    $($(#[$attribute])* $pattern =>
                        $crate::denial_report::world_denial_report!(@source $posture $(; $source)?)),+
                }
            }
        }

        impl worth_execution::report::Reportable for $ty {
            fn denial_class(&self) -> worth_execution::report::DenialClass {
                self.report_description().class
            }

            fn disposition(&self) -> worth_execution::report::Disposition {
                self.report_description().disposition
            }

            fn report_code(&self) -> worth_execution::report::ReportCode {
                self.report_description().code
            }

            fn diagnostic_summary(&self) -> &'static str {
                self.report_description().summary
            }
        }
    };
    (@posture (from $cause:expr)) => {{
        let cause: &dyn worth_execution::report::Reportable = $cause;
        (cause.denial_class(), cause.disposition())
    }};
    (@posture (via $cause:expr)) => { $cause.0 };
    (@posture (with $posture:expr)) => { $posture };
    (@posture ($class:ident, $disposition:expr)) => {
        (worth_execution::report::DenialClass::$class, $disposition)
    };
    (@source $posture:tt; $source:expr) => { Some($source) };
    (@source (via $cause:expr)) => { $cause.1 };
    (@source (from $cause:expr)) => { Some($cause) };
    (@source $posture:tt) => { None };
}

pub(crate) use world_denial_report;

pub(crate) struct WorldDenialDescription {
    pub(crate) code: worth_execution::report::ReportCode,
    pub(crate) class: worth_execution::report::DenialClass,
    pub(crate) disposition: worth_execution::report::Disposition,
    pub(crate) summary: &'static str,
}

mod execution;
pub(crate) use execution::{
    allocation_posture, array_posture, array_source, kernel_stop_posture, ordered_posture,
    ordered_source,
};

mod bridge;
pub(crate) use bridge::{
    async_request_posture, bridge_baseline, bridge_definition, bridge_fork, correspondence_posture,
    managed_async,
};
mod relational;
pub(crate) use relational::{
    native_branch_retirement, native_component, native_discovery, native_fork, native_publication,
    native_service_retirement, native_successor, publication_admission, publication_deferred,
    publication_read_dependency, recorded_component, recovery_stop_posture,
    result_snapshot_cleanup,
};
mod signal;
pub(crate) use signal::{
    signal_advance, signal_readmission, signal_retention, signal_source, signal_source_point,
};

use std::error::Error;
use worth_execution::report::{DenialClass, Disposition, Reportable};

type Posture = (DenialClass, Disposition);
// Some foreign refusal enums are typed vocabulary without Error. Keep their
// World boundary classification and borrow any actual Error they retained.
pub(crate) type Cause<'a> = (Posture, Option<&'a (dyn Error + 'static)>);

fn inherited(cause: &dyn Reportable) -> Cause<'_> {
    ((cause.denial_class(), cause.disposition()), Some(cause))
}

pub(crate) fn home_transition_admission(
    cause: &worth_proof::HomeProgramTransitionAdmissionDenial,
) -> Posture {
    use worth_execution::report::RetryHint::WithFreshAuthority;
    use worth_proof::HomeProgramTransitionAdmissionDenial as Denial;
    match cause {
        Denial::StaleIncarnation => (
            DenialClass::Conflict,
            Disposition::Retry(WithFreshAuthority),
        ),
        Denial::ForeignOwner => (DenialClass::Authorization, Disposition::Reauthorize),
        Denial::CommitmentMismatch | Denial::CallerAssociationMismatch | Denial::SourceMismatch => {
            (DenialClass::InvalidInput, Disposition::CorrectInput)
        }
    }
}

pub(crate) fn merge_parents_posture(
    cause: &worth_runtime_world_history_dag::facade::MergeParentsDenial,
) -> Posture {
    use worth_execution::report::RetryHint::AfterBasisAdvance;
    use worth_runtime_world_history_dag::facade::MergeParentsDenial as Denial;
    match cause {
        Denial::ForeignOwner => (DenialClass::Authorization, Disposition::Reauthorize),
        Denial::MainlineMoved => (DenialClass::Conflict, Disposition::Retry(AfterBasisAdvance)),
        Denial::SourceUnavailable => (DenialClass::NotFound, Disposition::Final),
        Denial::SameCommit => (DenialClass::InvalidInput, Disposition::CorrectInput),
    }
}

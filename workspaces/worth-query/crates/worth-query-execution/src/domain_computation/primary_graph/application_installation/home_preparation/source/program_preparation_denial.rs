//! The original owner cause remains typed across programme preparation refusal.
#[derive(Debug)]
pub enum QueryHomeSignalProgramPreparationDenial {
    Source(super::WorthQueryPrimaryGraphInstallationDenial),
    Producer(super::WorthQueryPrimaryGraphInstallationDenial),
    PrimaryGraph(super::WorthQueryPrimaryGraphInstallationDenial),
    Conditional(Box<crate::domain_computation::primary_graph::conditional_operation::WorthQueryConditionalRuntimeInstallationDenial>),
    Bridge(Box<worth_runtime_bridge::facade::BridgeConditionalDenial>),
    Authored(Box<worth_runtime_bridge::facade::BridgeAuthoredReadmissionDenial>),
}

worth_query_admission::query_denial_report!(
    QueryHomeSignalProgramPreparationDenial, "query.home.signal_program_preparation",
    "The Home's Signal programme could not be prepared.",
    match {
        Self::Source(cause) | Self::Producer(cause) | Self::PrimaryGraph(cause) => (from cause),
        Self::Conditional(cause) => (from cause.as_ref()),
        Self::Bridge(cause) => (from cause.as_ref()),
        Self::Authored(cause) => (from cause.as_ref()),
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphInstallationDenialKind as Kind;
    use std::error::Error;
    use worth_execution::report::{DenialClass, Reportable};
    use worth_query_execution_query::facade::{
        domain_computation::primary_graph::conditional_operation::{
            WorthQueryConditionalRuntimeInstallationDenial as Conditional,
            WorthQueryConditionalRuntimeInstallationDenialKind as ConditionalKind,
        },
        ports::ConditionalRuntimeInstallationDenialInternalPort as _,
    };
    use worth_runtime_bridge::facade::{BridgeAuthoredReadmissionDenial, BridgeConditionalDenial};

    #[test]
    fn preparation_keeps_each_owner_as_its_immediate_cause() {
        use QueryHomeSignalProgramPreparationDenial as Denial;
        let primary = || {
            super::super::WorthQueryPrimaryGraphInstallationDenial::new(
                Kind::ForeignRuntime,
                "foreign program",
            )
        };
        let cases = [
            (Denial::Source(primary()), DenialClass::Authorization),
            (Denial::Producer(primary()), DenialClass::Authorization),
            (Denial::PrimaryGraph(primary()), DenialClass::Authorization),
            (
                Denial::Conditional(Box::new(Conditional::from_kind_and_subject(
                    ConditionalKind::DuplicateBinding,
                    "duplicate program",
                ))),
                DenialClass::InvalidInput,
            ),
            (
                Denial::Bridge(Box::new(BridgeConditionalDenial::operation_route_refused(
                    "foreign owner route",
                ))),
                DenialClass::Authorization,
            ),
            (
                Denial::Authored(Box::new(
                    BridgeAuthoredReadmissionDenial::UnsupportedProgramFamily,
                )),
                DenialClass::InvalidInput,
            ),
        ];

        for (denial, expected) in cases {
            let source = Error::source(&denial).expect("preparation retains the owner denial");
            let cause: &dyn Reportable = match &denial {
                Denial::Source(cause) | Denial::Producer(cause) | Denial::PrimaryGraph(cause) => {
                    cause
                }
                Denial::Conditional(cause) => cause.as_ref(),
                Denial::Bridge(cause) => cause.as_ref(),
                Denial::Authored(cause) => cause.as_ref(),
            };
            assert!(std::ptr::addr_eq(source, cause as &dyn Error));
            assert_eq!(cause.denial_class(), expected);
            assert_eq!(denial.denial_class(), expected);
        }
    }
}

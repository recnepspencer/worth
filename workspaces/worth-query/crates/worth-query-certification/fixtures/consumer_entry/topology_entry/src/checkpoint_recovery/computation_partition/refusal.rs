//! Installation checks the determinism contract the owner must honor.

use worth_query_host::facade::application_contribution::{
    WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
    WorthQueryManagedComputationOwner,
};
use worth_query_host::facade::application_installation::WorthQueryApplicationPreparationDenial;
use worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenialKind;

use super::demand::RegionTotalsHandler;
use super::facts::Set;
use super::owner::{Installed, RegionTotalsOwner, Setup};
use super::*;

/// The single-partition owner. The serial binding lends its owner no reader,
/// so this owner cannot read the set's entries: it is installed, to show which
/// binding a declaration admits, and never run.
struct WholeInputOwner;
struct WholeInput;
impl<Computation>
    WorthQueryManagedComputationOwner<CheckpointSchema, PlanarFinalOutputFeature, Computation>
    for WholeInputOwner
where
    Computation: ApplicationManagedComputation<
        CheckpointSchema,
        PlanarFinalOutputFeature,
        Input = RegionEntries,
    >,
{
    type Prepared = WholeInput;
    type Computed = f64;
    type Output = f64;
    type Stopped = ();

    fn prepare(&self, _: &Set) -> Result<WholeInput, ()> {
        Ok(WholeInput)
    }

    fn compute(
        &self,
        _: &WholeInput,
        checkpoint: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<f64, WorthQueryManagedComputationDenial<()>> {
        checkpoint.advance(1)?;
        Ok(-0.0)
    }

    fn complete(&self, _: WholeInput, total: f64) -> Result<f64, ()> {
        Ok(total)
    }
}

/// A `Deterministic` computation bound to the single-partition owner: the
/// binding every such computation already has.
struct SerialOwner;
impl RegionTotalsBinding for SerialOwner {
    type Computation = SerialTotals;
    fn install(setup: &mut Setup<'_>) -> Installed {
        setup.computation::<PlanarFinalOutputFeature, SerialTotals, _>(WholeInputOwner)?;
        Ok(RegionTotalsHandler::idle())
    }
}

struct PartitionedOwnerOfEquivalent;
impl RegionTotalsBinding for PartitionedOwnerOfEquivalent {
    type Computation = EquivalentTotals;
    fn install(setup: &mut Setup<'_>) -> Installed {
        setup.partitioned_computation::<PlanarFinalOutputFeature, EquivalentTotals, _>(
            RegionTotalsOwner,
        )?;
        Ok(RegionTotalsHandler::idle())
    }
}

/// The denial installation gives the binding, or `None` when it installs.
fn installation_refusal<Binding: RegionTotalsBinding>(
) -> Option<WorthQueryPrimaryGraphInstallationDenialKind> {
    let _guard = checkpoint_recovery_test_guard();
    let installed = support::try_install_program_with_limits::<RegionTotalsProgram<Binding>>(
        None,
        Default::default(),
        support::limits(32, support::invalidation()),
        support::seed_cycle,
    );
    match installed.err().map(|denial| *denial) {
        None => None,
        Some(WorthQueryApplicationPreparationDenial::Contributions(denial)) => Some(denial.kind()),
        Some(other) => panic!("the contribution's own setup decides the binding: {other:?}"),
    }
}

#[cfg(test)]
mod serial {
    use super::*;
    #[test]
    fn deterministic_computation_keeps_its_single_partition_owner_binding() {
        assert_eq!(installation_refusal::<SerialOwner>(), None);
    }

    #[test]
    fn declared_equivalence_predicate_is_refused_at_installation() {
        assert_eq!(
            installation_refusal::<owner::PartitionedOwner>(),
            None,
            "the same owner and key install under the bitwise contract"
        );
        assert_eq!(
        installation_refusal::<PartitionedOwnerOfEquivalent>(),
        Some(
            WorthQueryPrimaryGraphInstallationDenialKind::ManagedComputationEquivalenceUnavailable
        )
    );
    }
}

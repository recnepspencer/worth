//! Compile the successor's actual Signal declarations while Native still serves A.
use super::super::source::{
    assembly::SignalBootstrapSchema,
    program_installation::{HomeServingProgramPreparation, HomeSignalProgramParts},
    QueryHomeAuthoredBindings, QueryHomeSignalProgramPreparationRefused,
};
use super::*;
use worth_query_execution_lineage::facade::primary_graph::root::home_retirement::PrimaryGraphSourceCustody;
use worth_runtime_bridge::facade::{
    BridgeConditionalRuntimeBuilder, RuntimeBridge, RuntimeBridgeRelationalSource,
};

pub struct PreparedHomeTransitionSignalProgram<S: ApplicationSchemaComposition, P> {
    pub(super) program: Box<HomeServingProgramPreparation<S, P>>,
    pub(super) builder: Box<BridgeConditionalRuntimeBuilder>,
    pub(super) bindings: QueryHomeAuthoredBindings,
    pub(super) contracts: Box<PreparedRelationalHomeProgramContracts>,
    pub(super) managed_sources: Arc<
        super::super::super::super::application_query::managed_index::ManagedSourceInstallation,
    >,
    pub(super) inventory: NativeSchemaInventory,
}

pub enum QueryHomeTransitionSignalPreparationRefused<S: ApplicationSchemaComposition, P> {
    Source {
        target: PreparedHomeProgramTransitionTarget<S, P>,
        cause: WorthQueryPrimaryGraphInstallationDenial,
    },
    Program {
        cause: Box<QueryHomeSignalProgramPreparationRefused<S, P>>,
        contracts: Box<PreparedRelationalHomeProgramContracts>,
    },
}

impl<S: ApplicationSchemaComposition, P> std::fmt::Debug
    for QueryHomeTransitionSignalPreparationRefused<S, P>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Source { cause, .. } => f.debug_tuple("Source").field(cause).finish(),
            Self::Program { cause, .. } => f.debug_tuple("Program").field(cause).finish(),
        }
    }
}

impl<S: ApplicationSchemaComposition, P> PreparedHomeProgramTransitionTarget<S, P> {
    pub fn stage_home_transition_signal_program(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
        registered: RuntimeBridgeRelationalSource,
        ordinary: RuntimeBridge,
        native: &RelationalRuntime,
    ) -> Result<
        PreparedHomeTransitionSignalProgram<S, P>,
        QueryHomeTransitionSignalPreparationRefused<S, P>,
    > {
        use QueryHomeTransitionSignalPreparationRefused as Refused;
        if ordinary.authoritative_source_profile()
            != Some(&registered.authoritative_source_profile())
            || native.runtime_instance_id() != self.contracts.runtime_instance_id()
        {
            return Err(Refused::Source {
                target: self,
                cause: author_source::denied("successor bindings require the original Home source"),
            });
        }

        let managed_views = Arc::new(
            super::super::super::super::application_query::derived_view::ManagedDerivedViewRegistry::with_sources(
                Arc::clone(&self._pending._managed_sources),
                &native.main_branch_identity(),
            ),
        );
        let invalidation = Arc::new(
            super::super::super::super::SourceInvalidationOwner::with_managed_views(
                self._pending._state.limits.world.invalidation_resources(),
                native.runtime_instance_id(),
                managed_views,
            ),
        );
        let owner = match PrimaryGraphSourceCustody::stage_home_transition_source(
            registered.clone(),
            &self.contracts,
            invalidation,
        ) {
            Ok(owner) => owner,
            Err(cause) => {
                return Err(Refused::Source {
                    target: self,
                    cause: author_source::denied(format!(
                        "successor source attachment refused: {cause:?}"
                    )),
                });
            }
        };
        let HomeTransitionTargetCustody {
            _state,
            _layout,
            _managed_sources,
            _source_initializer,
            _inventory,
        } = *self._pending;
        let schema = SignalBootstrapSchema {
            layout: _layout,
            source_initializer: _source_initializer,
            expected_invariant_inventory_digest: _inventory.digest(),
            receipt: None,
        };
        let parts = super::super::source::program_installation::prepare_with_source(
            phase, *_state, schema, None, registered, ordinary, None, None, owner,
        );
        let HomeSignalProgramParts {
            prepared,
            builder,
            bindings,
        } = match parts {
            Ok(parts) => parts,
            Err(cause) => {
                return Err(Refused::Program {
                    cause: Box::new(cause),
                    contracts: self.contracts,
                })
            }
        };
        Ok(PreparedHomeTransitionSignalProgram {
            program: Box::new(prepared),
            builder,
            bindings,
            contracts: self.contracts,
            managed_sources: _managed_sources,
            inventory: _inventory,
        })
    }
}

impl<S: ApplicationSchemaComposition, P> PreparedHomeTransitionSignalProgram<S, P> {
    pub fn native_contracts(&self) -> &PreparedRelationalHomeProgramContracts {
        &self.contracts
    }
}

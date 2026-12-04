use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisFieldsPort as _;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisOwnerPort as _;
use worth_relational_contracts::internal_port::runtime::operation_control::RelationalOperationControlOwnerPort as _;
use worth_relational_mutation::internal_port::mvcc::transaction::footprint::RelationalTransactionFootprintOwnerPort as _;
use worth_relational_mutation::internal_port::mvcc::transaction::intent::RelationalTransactionIntentOwnerPort as _;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationalBranchTransactionAdmissionDenial {
    HomeProgramTransition(
        crate::durability::medium::home_write_denial::RelationalHomeProgramWriteDenial,
    ),
    OwnerUnavailable,
    ForeignRuntime {
        expected_runtime_instance_id: u64,
        actual_runtime_instance_id: u64,
    },
    BasisIdentityMismatch,
    SettlementAuthorityRequired,
    UnknownBranch,
    Archived,
    Deleting,
    StaleBasis,
    MaterializationUnavailable,
    MaterializationAlreadyAvailable,
    RetentionCapacityExhausted,
    RetentionOwnerUnavailable,
    RetentionIdentityExhausted,
    RetentionInvariantViolation,
    Cancelled,
    TimedOut,
}

impl crate::runtime::RelationalRuntime {
    pub fn begin_branch_transaction(
        &self,
        basis: &crate::branch::AdmittedRelationalBranchBasis,
        intent: super::RelationalTransactionIntent,
    ) -> Result<super::BranchBoundRelationalTransaction, RelationalBranchTransactionAdmissionDenial>
    {
        self.begin_branch_transaction_with_control(
            basis,
            intent,
            crate::mvcc::RelationalOperationControl::uninterrupted(),
        )
    }

    pub fn begin_branch_transaction_with_control(
        &self,
        basis: &crate::branch::AdmittedRelationalBranchBasis,
        intent: super::RelationalTransactionIntent,
        control: crate::mvcc::RelationalOperationControl,
    ) -> Result<super::BranchBoundRelationalTransaction, RelationalBranchTransactionAdmissionDenial>
    {
        if control.branch_settlement().is_some() {
            return Err(RelationalBranchTransactionAdmissionDenial::SettlementAuthorityRequired);
        }
        self.begin_branch_transaction_with_scope(basis, intent, control, None, None)
    }

    /// Open one identity-carrying settlement under this installation's owner.
    ///
    /// ```compile_fail,E0308
    /// use worth_relational::facade::mvcc::RelationalCommitOrigin;
    /// let forged: RelationalCommitOrigin = RelationalCommitOrigin::BranchSettlement;
    /// ```
    pub fn begin_branch_settlement_transaction(
        &self,
        basis: &crate::branch::AdmittedRelationalBranchBasis,
        installed: &crate::mvcc::RelationalInstalledApplicationPublicationAuthority,
        proof: worth_proof::AdmittedBranchSettlement,
        admitted_at: worth_foundational::facade::CanonicalTimestamp,
    ) -> Result<super::BranchBoundRelationalTransaction, RelationalBranchTransactionAdmissionDenial>
    {
        use worth_relational_publication::internal_port::mvcc::publication::application_publication::RelationalInstalledApplicationPublicationAuthorityFieldsPort as _;

        if installed.runtime_instance_id() != self.runtime_instance_id()
            || !installed
                .authority()
                .admits_branch_settlement(&proof, settlement_target(basis))
        {
            return Err(RelationalBranchTransactionAdmissionDenial::SettlementAuthorityRequired);
        }
        let control = crate::mvcc::RelationalOperationControl::uninterrupted()
            .with_admission_time(admitted_at)
            .with_branch_settlement(proof);
        self.begin_branch_transaction_with_scope(
            basis,
            super::RelationalTransactionIntent::carrying_identities(),
            control,
            None,
            None,
        )
    }

    pub(crate) fn begin_branch_transaction_with_scope(
        &self,
        basis: &crate::branch::AdmittedRelationalBranchBasis,
        intent: super::RelationalTransactionIntent,
        control: crate::mvcc::RelationalOperationControl,
        home_step: Option<std::sync::Arc<crate::runtime::AdmittedRelationalHomeProgramStep>>,
        codec: Option<std::sync::Arc<crate::durability::RecoveredCodecPublicationCustody>>,
    ) -> Result<super::BranchBoundRelationalTransaction, RelationalBranchTransactionAdmissionDenial>
    {
        self.begin_branch_transaction_inner(basis, intent, control, home_step, codec, true, None)
    }

    /// Read-only in-memory staging transaction used solely by Native's
    /// pre-intent Home program transition cold-index budget preflight. Uses
    /// detached services so live transaction IDs and symbols never advance.
    pub(crate) fn begin_home_preflight_transaction(
        &self,
        basis: &crate::branch::AdmittedRelationalBranchBasis,
        intent: super::RelationalTransactionIntent,
        detached_services: &crate::runtime::RuntimeServices,
    ) -> Result<super::BranchBoundRelationalTransaction, RelationalBranchTransactionAdmissionDenial>
    {
        self.begin_branch_transaction_inner(
            basis,
            intent,
            crate::mvcc::RelationalOperationControl::uninterrupted(),
            None,
            None,
            false,
            Some(detached_services),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn begin_branch_transaction_inner(
        &self,
        basis: &crate::branch::AdmittedRelationalBranchBasis,
        intent: super::RelationalTransactionIntent,
        control: crate::mvcc::RelationalOperationControl,
        home_step: Option<std::sync::Arc<crate::runtime::AdmittedRelationalHomeProgramStep>>,
        codec: Option<std::sync::Arc<crate::durability::RecoveredCodecPublicationCustody>>,
        require_home_write_admission: bool,
        preflight_services: Option<&crate::runtime::RuntimeServices>,
    ) -> Result<super::BranchBoundRelationalTransaction, RelationalBranchTransactionAdmissionDenial>
    {
        if require_home_write_admission && let Some(medium) = self.durability.medium() {
            medium
                .admit_home_program_write(home_step.as_deref(), codec.as_deref())
                .map_err(RelationalBranchTransactionAdmissionDenial::HomeProgramTransition)?;
        }
        if codec
            .as_ref()
            .is_some_and(|custody| !custody.admits_source(basis))
        {
            return Err(RelationalBranchTransactionAdmissionDenial::BasisIdentityMismatch);
        }
        if basis.identity().runtime_instance_id() != self.runtime_instance_id() {
            return Err(RelationalBranchTransactionAdmissionDenial::ForeignRuntime {
                expected_runtime_instance_id: self.runtime_instance_id(),
                actual_runtime_instance_id: basis.identity().runtime_instance_id(),
            });
        }
        if basis.descriptor().runtime_instance_id() != self.runtime_instance_id()
            || basis.descriptor().branch_id() != basis.identity().branch_id()
            || basis.descriptor().root_identity() != basis.owner_inner().root.id()
        {
            return Err(RelationalBranchTransactionAdmissionDenial::BasisIdentityMismatch);
        }
        if !intent.admits_materialization_source(basis) {
            return Err(RelationalBranchTransactionAdmissionDenial::BasisIdentityMismatch);
        }
        let cell = self
            .history
            .branch_cell(basis.identity().branch_id())
            .filter(|cell| cell.identity() == basis.identity())
            .ok_or(RelationalBranchTransactionAdmissionDenial::UnknownBranch)?;
        let publication_cell = cell.publication_cell();
        let _coordination = publication_cell.coordination().enter();
        match publication_cell.enter_state().lifecycle_posture() {
            crate::branch::RelationalBranchLifecyclePosture::Live => {}
            crate::branch::RelationalBranchLifecyclePosture::Archived => {
                return Err(RelationalBranchTransactionAdmissionDenial::Archived);
            }
            crate::branch::RelationalBranchLifecyclePosture::Deleting => {
                return Err(RelationalBranchTransactionAdmissionDenial::Deleting);
            }
        }
        if !basis.is_current() {
            return Err(RelationalBranchTransactionAdmissionDenial::StaleBasis);
        }
        let unavailable = basis.owner_inner().root.has_materialization_unavailable();
        match intent.materialization_mode() {
            None if unavailable => {
                return Err(RelationalBranchTransactionAdmissionDenial::MaterializationUnavailable)
            }
            Some(super::RelationalMaterializationTransactionMode::Suspend) if unavailable => {
                return Err(RelationalBranchTransactionAdmissionDenial::MaterializationUnavailable)
            }
            Some(super::RelationalMaterializationTransactionMode::Rematerialize)
                if !unavailable =>
            {
                return Err(
                    RelationalBranchTransactionAdmissionDenial::MaterializationAlreadyAvailable,
                )
            }
            _ => {}
        }
        match control.observe(crate::mvcc::RelationalInterruptionBoundary::TransactionAdmission) {
            Some(event)
                if event.interruption()
                    == crate::mvcc::RelationalOperationInterruption::Cancelled =>
            {
                basis
                    .owner_inner()
                    .retention_binding
                    .record_interruption(event);
                return Err(RelationalBranchTransactionAdmissionDenial::Cancelled);
            }
            Some(event) => {
                basis
                    .owner_inner()
                    .retention_binding
                    .record_interruption(event);
                return Err(RelationalBranchTransactionAdmissionDenial::TimedOut);
            }
            None => {}
        }
        let retention =
            crate::history::retention::RelationalTransactionRetentionObligation::acquire(
                &basis.owner_inner().retention_binding,
                basis.identity().clone(),
                basis.owner_inner().root.clone(),
            )
            .map_err(|denial| {
                match denial {
            crate::history::retention::RelationalRetentionAcquisitionDenial::CapacityExhausted => {
                RelationalBranchTransactionAdmissionDenial::RetentionCapacityExhausted
            }
            crate::history::retention::RelationalRetentionAcquisitionDenial::OwnerUnavailable => {
                RelationalBranchTransactionAdmissionDenial::RetentionOwnerUnavailable
            }
            crate::history::retention::RelationalRetentionAcquisitionDenial::IdentityExhausted => {
                RelationalBranchTransactionAdmissionDenial::RetentionIdentityExhausted
            }
            crate::history::retention::RelationalRetentionAcquisitionDenial::RootSetTooLarge | crate::history::retention::RelationalRetentionAcquisitionDenial::BindingMismatch => {
                RelationalBranchTransactionAdmissionDenial::RetentionInvariantViolation
            }
        }
            })?;

        match control.observe(crate::mvcc::RelationalInterruptionBoundary::TransactionAdmission) {
            Some(event)
                if event.interruption()
                    == crate::mvcc::RelationalOperationInterruption::Cancelled =>
            {
                basis
                    .owner_inner()
                    .retention_binding
                    .record_interruption(event);
                drop(retention);
                return Err(RelationalBranchTransactionAdmissionDenial::Cancelled);
            }
            Some(event) => {
                basis
                    .owner_inner()
                    .retention_binding
                    .record_interruption(event);
                drop(retention);
                return Err(RelationalBranchTransactionAdmissionDenial::TimedOut);
            }
            None => {}
        }

        let footprint = super::RelationalTransactionFootprint::for_basis(basis);
        let maximum_savepoints = if intent.allow_nested_savepoints() {
            self.config.publication.policy.max_transaction_savepoints
        } else {
            0
        };
        let services = preflight_services.unwrap_or(&self.services);
        Ok(super::BranchBoundRelationalTransaction::from_state(
            super::bound::BranchBoundTransactionState {
                appendix_adoption: None,
                authored_coupling: None,
                prepared_coupled_commands: std::sync::Mutex::new(None),
                content: Default::default(),
                symbols: services.symbols.clone(),
                read_leases: Default::default(),
                // Each transaction admits into its own residency (Store M4 D1).
                basis: basis.for_operation(),
                mutation_authority: crate::branch::issue_relational_branch_mutation_authority(),
                transaction_id: services.next_transaction_id(),
                intent,
                schema_authority_input: None,
                home_target: None,
                home_step,
                home_target_coverage: None,
                recovered_codec_publication_custody: codec,
                schema_origin: super::TransactionSchemaOrigin::BasisRoot,
                schema_authority: basis.owner_inner().root.retained_schema_authority(),
                overlay: super::DetachedRelationalTransactionOverlay::default(),
                has_direct_reads: false,
                maximum_savepoints,
                footprint,
                savepoints: Vec::new(),
                next_savepoint_ordinal: 1,
                last_merged_plan: None,
                pending_symbols: None,
                client_key_symbol_policy: self.config.identity.client_key_symbol_policy,
                retention: std::sync::Arc::new(retention),
                control,
                naming_plan: None,
                recorded_output_publication: None,
            },
        ))
    }

    pub(crate) fn begin_branch_transaction_with_owner_inputs(
        &self,
        owner_inputs: crate::mvcc::RelationalTransactionValidationInput,
    ) -> Result<super::BranchBoundRelationalTransaction, RelationalBranchTransactionAdmissionDenial>
    {
        let mut transaction = self.begin_branch_transaction_with_scope(
            owner_inputs.basis(),
            owner_inputs.intent().clone(),
            owner_inputs.control().clone(),
            owner_inputs.home_step().cloned(),
            owner_inputs.recovered_codec_publication_custody().cloned(),
        )?;
        owner_inputs.apply_owner_inputs_to(&mut transaction);
        Ok(transaction)
    }
}

pub(crate) fn settlement_target(
    basis: &crate::branch::AdmittedRelationalBranchBasis,
) -> worth_proof::BranchSettlementTarget {
    worth_proof::BranchSettlementTarget {
        runtime_instance: basis.identity().runtime_instance_id(),
        root: basis.descriptor().root_identity(),
        truth_version: basis.truth_version().as_u64(),
    }
}

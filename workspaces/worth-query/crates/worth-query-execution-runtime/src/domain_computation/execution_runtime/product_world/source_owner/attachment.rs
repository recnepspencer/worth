//! A Home source supplies its own actual Native handle and existing registries.
use super::*;
use worth_relational::facade::runtime::RelationalInitialSchemaInstallationReceipt;

impl WorthQueryRelationalSourceOwner {
    pub fn attach_home_source(
        source: RuntimeBridgeRelationalSource,
        receipt: &RelationalInitialSchemaInstallationReceipt,
        invalidation_owner: Arc<dyn crate::ports::RelationalSourceInvalidationPort>,
    ) -> Result<Self, HomeSourceAttachmentDenial> {
        let runtime = source.query_runtime_handle();
        let runtime_instance_id = runtime.runtime_instance_id();
        if runtime_instance_id != receipt.runtime_instance_id() {
            return Err(HomeSourceAttachmentDenial::ForeignInstalledNative);
        }
        // Only after authentic installed-Native identity matches may Query
        // activate a publication companion or lend any bootstrap effect lane.
        Self::from_registered_handle(runtime, source, runtime_instance_id, invalidation_owner)
            .map_err(HomeSourceAttachmentDenial::Installation)
    }
    /// Stage against the actual Native receiver without replacing its live companion.
    pub fn stage_home_transition_source(
        source: RuntimeBridgeRelationalSource,
        target: &worth_relational::facade::runtime::PreparedRelationalHomeProgramContracts,
        invalidation_owner: Arc<dyn crate::ports::RelationalSourceInvalidationPort>,
    ) -> Result<Self, HomeSourceAttachmentDenial> {
        let runtime = source.query_runtime_handle();
        let runtime_instance_id = runtime.runtime_instance_id();
        if runtime_instance_id != target.runtime_instance_id() {
            return Err(HomeSourceAttachmentDenial::ForeignInstalledNative);
        }
        Ok(Self::from_source_parts(
            runtime,
            source,
            runtime_instance_id,
            invalidation_owner,
            CanonicalSubscription::Transition(Arc::new(StagedCanonicalSubscription {
                schema: target.schema_digest(),
                catalog: target.catalog_digest(),
                installed: Default::default(),
            })),
        ))
    }

    pub fn activate_home_transition_source(
        &self,
        receipt: &RelationalInitialSchemaInstallationReceipt,
        activation: &worth_proof::AdmittedHomeProgramTransitionSuccessor<
            worth_foundational::facade::HomeProgramTransitionInstallationBinding,
        >,
    ) -> Result<(), HomeSourceAttachmentDenial> {
        let CanonicalSubscription::Transition(slot) = &self.canonical_subscription else {
            unreachable!("only a staged source activates a transition companion");
        };
        let target = activation.binding().target();
        if receipt.runtime_instance_id() != self.runtime_instance_id
            || receipt.schema_authority_digest() != slot.schema.bytes()
            || target.schema() != slot.schema
            || target.catalog() != slot.catalog
        {
            return Err(HomeSourceAttachmentDenial::ForeignInstalledNative);
        }
        self.runtime
            .with_runtime(|native| native.admit_home_program_transition_installation(activation))
            .map_err(|_| HomeSourceAttachmentDenial::ForeignInstalledNative)?;
        assert!(slot.installed.get().is_none());
        let subscription = Self::register_companion(&self.source, &self.invalidation_owner)
            .map_err(HomeSourceAttachmentDenial::Installation)?;
        assert!(slot.installed.set(subscription).is_ok());
        Ok(())
    }
}

#[derive(Debug)]
pub enum HomeSourceAttachmentDenial {
    ForeignInstalledNative,
    #[allow(
        dead_code,
        reason = "The typed diagnostic or custody payload stays owned through return and Drop; this owner does not inspect it"
    )]
    Installation(WorthQueryRelationalSourceInstallationDenial),
}

worth_query_admission::query_denial_report!(HomeSourceAttachmentDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::ForeignInstalledNative => description!(
            "query.runtime.home_source_attachment.foreign_installed_native",
            Conflict,
            "Home source attachment: foreign installed native.",
        ),
        Self::Installation(cause) => description!(
            "query.runtime.home_source_attachment.installation",
            from cause,
            "Home source attachment: installation.",
        ),
    }
});

impl std::error::Error for HomeSourceAttachmentDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Installation(cause) => Some(cause),
            Self::ForeignInstalledNative => None,
        }
    }
}

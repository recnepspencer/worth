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

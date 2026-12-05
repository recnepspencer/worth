//! Source-owned producer declarations compile independently of the Native publisher.
use super::super::{
    application_contribution::WorthQueryInstalledApplicationProducerRegistry,
    root::application_publication::ApplicationPublication,
    WorthQueryPrimaryGraphInstallationDenial as Denial,
    WorthQueryPrimaryGraphInstallationDenialKind as Kind,
};
use std::sync::Arc;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::identity::KindId;

pub(super) struct PreparedSourceScopeOwnership(Vec<(String, KindId)>);

impl PreparedSourceScopeOwnership {
    pub(super) fn compile<S: ApplicationSchema>(
        layout: &super::super::WorthQueryPrimaryGraphLayout,
        producers: &WorthQueryInstalledApplicationProducerRegistry<S>,
    ) -> Result<Self, Denial> {
        producers
            .source_scope_owned_producers()
            .map(|(producer, entity)| {
                layout
                    .entity_kind(entity)
                    .map(|kind| (producer.to_owned(), kind))
                    .ok_or_else(|| {
                        Denial::new(Kind::ProducerOwnershipRequiresEntitySourceScope, producer)
                    })
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub(super) fn attach(self, mut publication: ApplicationPublication) -> ApplicationPublication {
        if !self.0.is_empty() {
            publication.native = publication.native.with_source_scope_owned_producers(self.0);
        }
        publication
    }

    pub(super) fn bind(
        self,
        publication: &mut Option<Arc<ApplicationPublication>>,
    ) -> Result<(), Denial> {
        let Self(declarations) = self;
        let Some((first_producer, _)) = declarations.first() else {
            return Ok(());
        };
        let publisher = publication.take().ok_or_else(|| {
            Denial::new(
                Kind::ProducerOwnershipRequiresEntitySourceScope,
                first_producer.clone(),
            )
        })?;
        let publisher = match Arc::try_unwrap(publisher) {
            Ok(publisher) => publisher,
            Err(retained) => {
                *publication = Some(retained);
                return Err(Denial::new(
                    Kind::AlreadyInstalled,
                    "source-scope ownership must be sealed before publisher sharing",
                ));
            }
        };
        *publication = Some(Arc::new(Self(declarations).attach(publisher)));
        Ok(())
    }
}

//! Schema-typed fragment loans retain the original reader's admitted port.

use super::{
    AdmittedReadPort, FragmentDenial, Inspecting, ReadPort, Reading, RefusalRetention, View,
};
use std::marker::PhantomData;
use worth_query_declaration::facade::application_schema::{fragment::Fragment, ApplicationSchema};
use worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog as Catalog;

/// Fragment reads and observed targets from one admitted decision.
pub struct ErasedDecisionFragmentReader<'a, S: ApplicationSchema> {
    catalog: &'a Catalog,
    port: &'a mut dyn AdmittedReadPort,
    schema: PhantomData<fn() -> S>,
}

impl<'a, S: ApplicationSchema> ErasedDecisionFragmentReader<'a, S> {
    pub(crate) fn new(catalog: &'a Catalog, port: &'a mut dyn AdmittedReadPort) -> Self {
        Self {
            catalog,
            port,
            schema: PhantomData,
        }
    }

    pub fn fragment<F: Fragment>(
        &mut self,
        marker: F,
    ) -> Result<View<'_, F, Reading<'_>>, FragmentDenial> {
        let definition = self
            .catalog
            .fragment(marker)
            .ok_or(FragmentDenial::NotInstalled { fragment: F::NAME })?;
        Ok(View::reading(definition, self.port, None))
    }
}

/// Read-only fragment access from one producer capture, including its refusal retention.
pub struct ErasedProducerFragmentReader<'a, S: ApplicationSchema> {
    catalog: &'a Catalog,
    port: &'a mut dyn ReadPort,
    refusals: &'a dyn RefusalRetention,
    schema: PhantomData<fn() -> S>,
}

impl<'a, S: ApplicationSchema> ErasedProducerFragmentReader<'a, S> {
    pub(crate) fn new(
        catalog: &'a Catalog,
        port: &'a mut dyn ReadPort,
        refusals: &'a dyn RefusalRetention,
    ) -> Self {
        Self {
            catalog,
            port,
            refusals,
            schema: PhantomData,
        }
    }

    pub fn fragment<F: Fragment>(
        &mut self,
        marker: F,
    ) -> Result<View<'_, F, Inspecting<'_>>, FragmentDenial> {
        inspection_view(self.catalog, marker, self.port, Some(self.refusals))
    }
}

/// Every inspecting view opens here, over the reader that will serve its reads.
pub(crate) fn inspection_view<'a, F: Fragment, Basis>(
    catalog: &'a Catalog,
    marker: F,
    port: &'a mut dyn ReadPort,
    refusals: Option<&'a dyn RefusalRetention>,
) -> Result<View<'a, F, Inspecting<'a, Basis>>, FragmentDenial> {
    match catalog.fragment(marker) {
        Some(definition) => Ok(View::reading(definition, port, refusals)),
        None => Err(super::access::retained(
            refusals,
            FragmentDenial::NotInstalled { fragment: F::NAME },
        )),
    }
}

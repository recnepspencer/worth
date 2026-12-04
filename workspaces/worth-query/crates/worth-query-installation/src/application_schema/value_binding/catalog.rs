use std::collections::BTreeMap;
use std::fmt;
use std::panic::{RefUnwindSafe, UnwindSafe};
use std::sync::Arc;

use worth_query_declaration::facade::application_schema::{
    fragment::FragmentCatalog, ApplicationFieldBindingLocus, ApplicationFieldBindingOwnerKind,
};

use super::exclusion_groups::WorthQueryInstalledAspectExclusionGroup;
use super::WorthQueryInstalledApplicationValueBinding;

type InstalledBindings = Vec<(
    ApplicationFieldBindingLocus,
    Arc<WorthQueryInstalledApplicationValueBinding>,
)>;

trait FragmentCatalogBacking: Send + Sync + UnwindSafe + RefUnwindSafe {
    fn as_catalog(&self) -> &FragmentCatalog;
}

impl FragmentCatalogBacking for FragmentCatalog {
    fn as_catalog(&self) -> &FragmentCatalog {
        self
    }
}

trait FormatsBacking: Send + Sync + UnwindSafe + RefUnwindSafe {
    fn as_formats(&self) -> &super::content::Formats;
}

impl FormatsBacking for super::content::Formats {
    fn as_formats(&self) -> &super::content::Formats {
        self
    }
}

trait InstalledBindingsBacking: Send + Sync + UnwindSafe + RefUnwindSafe {
    fn as_bindings(&self) -> &InstalledBindings;
}

impl InstalledBindingsBacking for InstalledBindings {
    fn as_bindings(&self) -> &InstalledBindings {
        self
    }
}

/// Immutable installed bindings indexed by their exact field locus.
#[derive(Clone)]
pub struct WorthQueryInstalledApplicationValueBindingCatalog {
    fragments: Arc<dyn FragmentCatalogBacking>,
    exclusion_groups: Arc<BTreeMap<String, Vec<WorthQueryInstalledAspectExclusionGroup>>>,
    content_formats: Arc<dyn FormatsBacking>,
    bindings: Arc<dyn InstalledBindingsBacking>,
}

impl Default for WorthQueryInstalledApplicationValueBindingCatalog {
    fn default() -> Self {
        Self {
            fragments: Arc::new(FragmentCatalog::default()),
            exclusion_groups: Arc::default(),
            content_formats: Arc::new(super::content::Formats::default()),
            bindings: Arc::new(InstalledBindings::default()),
        }
    }
}

impl fmt::Debug for WorthQueryInstalledApplicationValueBindingCatalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorthQueryInstalledApplicationValueBindingCatalog")
            .field("fragments", self.fragments_ref())
            .field("content_formats", self.content_formats_ref())
            .field("bindings", self.bindings_ref())
            .finish()
    }
}

#[derive(Debug)]
pub enum AdmittedFieldBindingStop<E> {
    Admission(E),
    AccountingOverflow,
}

impl WorthQueryInstalledApplicationValueBindingCatalog {
    fn fragments_ref(&self) -> &FragmentCatalog {
        FragmentCatalogBacking::as_catalog(&*self.fragments)
    }

    fn content_formats_ref(&self) -> &super::content::Formats {
        FormatsBacking::as_formats(&*self.content_formats)
    }

    fn bindings_ref(&self) -> &InstalledBindings {
        InstalledBindingsBacking::as_bindings(&*self.bindings)
    }

    /// Whether both catalogues retain the same immutable installed backing.
    ///
    /// Cloning retains this identity; independently installing equal bindings
    /// does not. This comparison grants no request, snapshot or publication
    /// authority.
    pub fn same_installation_as(&self, other: &Self) -> bool {
        std::ptr::eq(self.bindings_ref(), other.bindings_ref())
            && std::ptr::eq(self.content_formats_ref(), other.content_formats_ref())
            && std::ptr::eq(self.fragments_ref(), other.fragments_ref())
    }

    pub(crate) fn new(
        content_formats: super::content::Formats,
        bindings: BTreeMap<
            ApplicationFieldBindingLocus,
            WorthQueryInstalledApplicationValueBinding,
        >,
        fragments: FragmentCatalog,
    ) -> Self {
        // The catalogue's immutable lookup uses the same canonical field
        // order as the installing BTreeMap.
        let bindings: InstalledBindings = bindings
            .into_iter()
            .map(|(key, value)| (key, Arc::new(value)))
            .collect();
        Self {
            exclusion_groups: Arc::new(super::exclusion_groups::lower(&fragments)),
            fragments: Arc::new(fragments),
            content_formats: Arc::new(content_formats),
            bindings: Arc::new(bindings),
        }
    }

    pub fn fragment<F: worth_query_declaration::facade::application_schema::fragment::Fragment>(
        &self,
        marker: F,
    ) -> Option<&worth_query_declaration::facade::application_schema::fragment::FragmentDefinition>
    {
        self.fragments_ref().fragment(marker)
    }

    pub fn exclusion_groups<'a>(
        &'a self,
        entity: &str,
    ) -> impl Iterator<
        Item = &'a worth_foundational::AspectExclusionGroupSpec<
            std::collections::BTreeSet<worth_foundational::AspectKey>,
        >,
    > + use<'a> {
        self.exclusion_groups.get(entity).into_iter().flatten()
    }

    pub fn fragments(&self) -> &FragmentCatalog {
        self.fragments_ref()
    }

    pub fn field(
        &self,
        entity: &str,
        aspect: &str,
        field: &str,
    ) -> Option<&WorthQueryInstalledApplicationValueBinding> {
        self.field_for_owner(
            ApplicationFieldBindingOwnerKind::Entity,
            entity,
            aspect,
            field,
        )
    }

    pub fn relation_field(
        &self,
        relation: &str,
        aspect: &str,
        field: &str,
    ) -> Option<&WorthQueryInstalledApplicationValueBinding> {
        self.field_for_owner(
            ApplicationFieldBindingOwnerKind::Relation,
            relation,
            aspect,
            field,
        )
    }

    fn field_for_owner(
        &self,
        owner: ApplicationFieldBindingOwnerKind,
        name: &str,
        aspect: &str,
        field: &str,
    ) -> Option<&WorthQueryInstalledApplicationValueBinding> {
        self.find_field(owner, name, aspect, field).map(Arc::as_ref)
    }

    fn find_field(
        &self,
        owner: ApplicationFieldBindingOwnerKind,
        entity: &str,
        aspect: &str,
        field: &str,
    ) -> Option<&Arc<WorthQueryInstalledApplicationValueBinding>> {
        let bindings = self.bindings_ref();
        let sought = (entity, aspect, field, owner);
        let index = bindings
            .binary_search_by(|(locus, _)| locus.coordinate().cmp(&sought))
            .ok()?;
        Some(&bindings[index].1)
    }

    /// Inspect the existing immutable catalogue after funding its lookup.
    pub fn field_admitted<E>(
        &self,
        entity: &str,
        aspect: &str,
        field: &str,
        prepare: &mut impl FnMut(u64, u64) -> Result<(), E>,
    ) -> Result<Option<&WorthQueryInstalledApplicationValueBinding>, AdmittedFieldBindingStop<E>>
    {
        self.field_for_owner_admitted(
            ApplicationFieldBindingOwnerKind::Entity,
            entity,
            aspect,
            field,
            prepare,
        )
    }

    pub fn relation_field_admitted<E>(
        &self,
        relation: &str,
        aspect: &str,
        field: &str,
        prepare: &mut impl FnMut(u64, u64) -> Result<(), E>,
    ) -> Result<Option<&WorthQueryInstalledApplicationValueBinding>, AdmittedFieldBindingStop<E>>
    {
        self.field_for_owner_admitted(
            ApplicationFieldBindingOwnerKind::Relation,
            relation,
            aspect,
            field,
            prepare,
        )
    }

    /// Retain the actual immutable entry after the same admitted field lookup.
    pub fn shared_field_admitted<E>(
        &self,
        entity: &str,
        aspect: &str,
        field: &str,
        prepare: &mut impl FnMut(u64, u64) -> Result<(), E>,
    ) -> Result<Option<Arc<WorthQueryInstalledApplicationValueBinding>>, AdmittedFieldBindingStop<E>>
    {
        self.entry_for_owner_admitted(
            ApplicationFieldBindingOwnerKind::Entity,
            entity,
            aspect,
            field,
            prepare,
        )
        .map(|entry| entry.cloned())
    }

    fn field_for_owner_admitted<E>(
        &self,
        owner: ApplicationFieldBindingOwnerKind,
        entity: &str,
        aspect: &str,
        field: &str,
        prepare: &mut impl FnMut(u64, u64) -> Result<(), E>,
    ) -> Result<Option<&WorthQueryInstalledApplicationValueBinding>, AdmittedFieldBindingStop<E>>
    {
        self.entry_for_owner_admitted(owner, entity, aspect, field, prepare)
            .map(|entry| entry.map(Arc::as_ref))
    }

    fn entry_for_owner_admitted<E>(
        &self,
        owner: ApplicationFieldBindingOwnerKind,
        entity: &str,
        aspect: &str,
        field: &str,
        prepare: &mut impl FnMut(u64, u64) -> Result<(), E>,
    ) -> Result<Option<&Arc<WorthQueryInstalledApplicationValueBinding>>, AdmittedFieldBindingStop<E>>
    {
        let input = entity
            .len()
            .checked_add(aspect.len())
            .and_then(|n| n.checked_add(field.len()))
            .ok_or(AdmittedFieldBindingStop::AccountingOverflow)?;
        let per_key = input
            .checked_add(3)
            .ok_or(AdmittedFieldBindingStop::AccountingOverflow)?;
        let count = self.bindings_ref().len();
        let levels = usize::BITS.saturating_sub(count.max(1).leading_zeros()) as usize;
        // Binary search can compare the selected locus once more at the end.
        let comparisons = levels
            .checked_add(1)
            .ok_or(AdmittedFieldBindingStop::AccountingOverflow)?;
        let work = comparisons
            .checked_mul(per_key)
            .and_then(|n| n.checked_add(2))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(AdmittedFieldBindingStop::AccountingOverflow)?;
        prepare(work, 0).map_err(AdmittedFieldBindingStop::Admission)?;
        Ok(self.find_field(owner, entity, aspect, field))
    }

    pub fn content_formats(&self) -> impl ExactSizeIterator<Item = &worth_query_declaration::facade::application_schema::ApplicationContentBindingRecipe>{
        self.content_formats_ref().values().map(Arc::as_ref)
    }
    pub fn bindings(
        &self,
    ) -> impl ExactSizeIterator<Item = &WorthQueryInstalledApplicationValueBinding> {
        self.bindings_ref()
            .iter()
            .map(|(_, binding)| binding.as_ref())
    }

    pub fn len(&self) -> usize {
        self.bindings_ref().len()
    }

    pub fn is_empty(&self) -> bool {
        self.bindings_ref().is_empty()
    }
}

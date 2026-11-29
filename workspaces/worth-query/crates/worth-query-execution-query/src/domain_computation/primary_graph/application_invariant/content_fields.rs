//! Installed content field metadata, lowered once alongside each rule.
use std::collections::BTreeMap;
use worth_foundational::facade::AspectFieldLocator;
use worth_query_declaration::facade::application_schema::{
    ApplicationFieldBindingLocus, ApplicationFieldBindingOwnerKind as Owner,
    ApplicationFieldPresence as Presence,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog;
use worth_relational::facade::identity::KindId;

pub struct InvariantContentFields {
    pub bindings: WorthQueryInstalledApplicationValueBindingCatalog,
    pub fields: BTreeMap<ApplicationFieldBindingLocus, InvariantContentField>,
}
impl InvariantContentFields {
    pub fn lower(
        bindings: WorthQueryInstalledApplicationValueBindingCatalog,
        layout: &super::super::schema_layout::WorthQueryPrimaryGraphLayout,
    ) -> Self {
        let fields = bindings
            .bindings()
            .filter_map(|binding| {
                let locus = binding.locus();
                let (kind, locator, absence, presence) = match locus.owner_kind() {
                    Owner::Entity => {
                        let field = layout.field(locus.entity(), locus.aspect(), locus.field())?;
                        let contract = layout
                            .aspect_contract(locus.entity(), field.locator.aspect().aspect_key())?;
                        let presence = if layout.field_is_optional(locus.entity(), &field.locator) {
                            Presence::Optional
                        } else {
                            Presence::Required
                        };
                        (
                            field.entity_kind,
                            &field.locator,
                            contract.absence(),
                            presence,
                        )
                    }
                    Owner::Relation => {
                        let relation = layout.relation(locus.entity())?;
                        let locator = layout.relation_field_locator(
                            locus.entity(),
                            locus.aspect(),
                            locus.field(),
                        )?;
                        let contract =
                            layout.relation_aspect_contract(locus.entity(), locus.aspect())?;
                        (
                            relation.kind,
                            locator,
                            contract.absence(),
                            Presence::Required,
                        )
                    }
                };
                Some((
                    locus.clone(),
                    InvariantContentField {
                        kind,
                        locator: locator.clone(),
                        aspect_absence: absence,
                        presence,
                    },
                ))
            })
            .collect();
        Self { bindings, fields }
    }
}

pub struct InvariantContentField {
    pub kind: KindId,
    pub locator: AspectFieldLocator,
    pub aspect_absence: worth_foundational::facade::AbsenceLaw,
    pub presence: worth_query_declaration::facade::application_schema::ApplicationFieldPresence,
}

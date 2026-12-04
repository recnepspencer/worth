//! Original A role candidates are validated by A's normal compiler output.
use super::*;
impl PhysicalIdentityBindings {
    pub(in crate::schema_layout) fn readmit(
        schema: &ErasedApplicationSchemaDeclaration,
        contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
        values: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
        source: &RelationalSchemaRegistry,
        maximum_kind: Option<KindId>,
        maximum_aspect: Option<AspectIdentity>,
    ) -> Result<Option<Self>, WorthQuerySchemaLayoutDenial> {
        // A real birth-only partial Home has no Query installation. Preserve
        // its existing missing-bootstrap owner path; this issues no old roles.
        let snapshot = source.authority_snapshot();
        if snapshot.entity_kinds.is_empty()
            && snapshot.relation_kinds.is_empty()
            && maximum_kind.is_none()
        {
            return Ok(None);
        }
        let (entities, relations) = source_application::resolve(
            schema,
            &super::super::registry_lowering::lower_application_contract_bindings(
                contracts, values,
            ),
            source,
            &snapshot,
        )?;
        Self::from_snapshot(
            source,
            &snapshot,
            entities,
            relations,
            maximum_kind,
            maximum_aspect,
        )
        .map(Some)
    }
    pub(in crate::schema_layout) fn require_original(
        &self,
        compiled: &RelationalSchemaRegistry,
        source: &RelationalSchemaRegistry,
    ) -> Result<(), WorthQuerySchemaLayoutDenial> {
        let installed = compiled.authority_snapshot();
        let stored = source.authority_snapshot();
        for kind in &installed.entity_kinds {
            let installed = compiled
                .entity_registration(kind.kind_id)
                .map_err(relational_schema_denial)?;
            let stored = source.entity_registration(kind.kind_id).map_err(|_| {
                registration_mismatch::mismatch(format!(
                    "entity {}: kind missing from stored registration",
                    installed.kind_name
                ))
            })?;
            if let Some(denial) = registration_mismatch::entity(stored, installed) {
                return Err(denial);
            }
        }
        for kind in &installed.relation_kinds {
            let installed = compiled
                .relation_registration(kind.kind_id)
                .map_err(relational_schema_denial)?;
            let stored = source.relation_registration(kind.kind_id).map_err(|_| {
                registration_mismatch::mismatch(format!(
                    "relation {}: kind missing from stored registration",
                    installed.kind_name
                ))
            })?;
            if let Some(denial) = registration_mismatch::relation(stored, installed) {
                return Err(denial);
            }
        }
        // The installed roles all exist in the stored inventory. If the inventories
        // differ in size, locate the remaining stored role by its exact identity.
        if installed.entity_kinds.len() != stored.entity_kinds.len() {
            for kind in &stored.entity_kinds {
                if compiled.entity_registration(kind.kind_id).is_err() {
                    return Err(registration_mismatch::mismatch(format!(
                        "entity {}: kind missing from installed registration",
                        kind.kind_name
                    )));
                }
            }
        }
        if installed.relation_kinds.len() != stored.relation_kinds.len() {
            for kind in &stored.relation_kinds {
                if compiled.relation_registration(kind.kind_id).is_err() {
                    return Err(registration_mismatch::mismatch(format!(
                        "relation {}: kind missing from installed registration",
                        kind.kind_name
                    )));
                }
            }
        }
        if installed.persistent_name_schemes != stored.persistent_name_schemes
            || installed.kind_name_schemes != stored.kind_name_schemes
        {
            return Err(invalid_member(
                "original persistent-name schemes differ from the installed meaning",
            ));
        }
        Ok(())
    }
}

/// Name/class select candidates; actual authored slots are already excluded.
/// The original-A compiler subsequently checks the complete private grammar.
pub(in crate::schema_layout) fn private_entity_role(
    registry: &RelationalSchemaRegistry,
    snapshot: &SchemaAuthoritySnapshot,
    application: &BTreeSet<KindId>,
    name: &str,
    aspect: &str,
) -> Result<(KindId, AspectIdentity), WorthQuerySchemaLayoutDenial> {
    let mut selected = None;
    for kind in snapshot
        .entity_kinds
        .iter()
        .filter(|kind| kind.kind_name == name && !application.contains(&kind.kind_id))
    {
        let registration = registry
            .entity_registration(kind.kind_id)
            .map_err(relational_schema_denial)?;
        for binding in &registration.aspect_contract_declarations.aspects {
            if binding.contract.key().as_str() == aspect
                && selected
                    .replace((kind.kind_id, binding.contract.identity()))
                    .is_some()
            {
                return Err(registration_mismatch::mismatch(format!(
                    "entity {name}: ambiguous platform aspect {aspect}"
                )));
            }
        }
    }
    selected.ok_or_else(|| {
        registration_mismatch::mismatch(format!(
            "entity {name}: required platform aspect {aspect} is missing"
        ))
    })
}

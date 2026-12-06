mod aspect_removal;
use worth_query_declaration::facade::application_schema::ApplicationSchemaBindingIdentity;

use crate::application_schema::WorthQueryInstalledApplicationSchemaContractCatalog;
use crate::domain_operation::{
    WorthQueryOperationEntityTouchScope, WorthQueryOperationFieldTouchScope,
    WorthQueryOperationRelationFieldTouchScope, WorthQueryOperationRelationTouchScope,
    WorthQueryOperationTouchContract, WorthQueryOperationTouchScope,
};
use crate::package::WorthQueryPortableOperationTouchScope;

pub(crate) fn install_portable_graph_touches(
    binding: &ApplicationSchemaBindingIdentity,
    catalog: &WorthQueryInstalledApplicationSchemaContractCatalog,
    portable: &[WorthQueryPortableOperationTouchScope],
    reads: &crate::domain_operation::WorthQueryOperationGraphReadContract,
) -> Result<(WorthQueryOperationTouchContract, usize), ()> {
    let scopes = portable
        .iter()
        .map(|scope| match scope {
            WorthQueryPortableOperationTouchScope::RemoveAspect {
                entity, contract, ..
            } => aspect_removal::install(binding, catalog, entity, contract, reads),
            WorthQueryPortableOperationTouchScope::InitializeRelationField {
                relation,
                from,
                to,
                contract,
                field_path,
                ..
            }
            | WorthQueryPortableOperationTouchScope::WriteRelationField {
                relation,
                from,
                to,
                contract,
                field_path,
                ..
            } => {
                let installed = catalog
                    .relation_aspect(relation, contract.key().as_str())
                    .ok_or(())?;
                if installed.contract() != contract
                    || field_path.fields().len() != 1
                    || !installed.contains_field(&field_path.fields()[0])
                {
                    return Err(());
                }
                let field = WorthQueryOperationRelationFieldTouchScope::new(
                    WorthQueryOperationRelationTouchScope::new(
                        binding.clone(),
                        relation.clone(),
                        from.clone(),
                        to.clone(),
                    ),
                    installed,
                    field_path.clone(),
                );
                Ok(match scope {
                    WorthQueryPortableOperationTouchScope::InitializeRelationField { .. } => {
                        WorthQueryOperationTouchScope::InitializeRelationField(field)
                    }
                    _ => WorthQueryOperationTouchScope::WriteRelationField(field),
                })
            }
            WorthQueryPortableOperationTouchScope::CreateEntity { entity, .. } => {
                Ok(WorthQueryOperationTouchScope::CreateEntity(
                    WorthQueryOperationEntityTouchScope::new(binding.clone(), entity.clone()),
                ))
            }
            WorthQueryPortableOperationTouchScope::DeleteEntity { entity, .. } => {
                Ok(WorthQueryOperationTouchScope::DeleteEntity(
                    WorthQueryOperationEntityTouchScope::new(binding.clone(), entity.clone()),
                ))
            }
            WorthQueryPortableOperationTouchScope::InitializeField {
                entity,
                contract,
                field_path,
                ..
            }
            | WorthQueryPortableOperationTouchScope::WriteField {
                entity,
                contract,
                field_path,
                ..
            } => {
                let installed = catalog.aspect(entity, contract.key().as_str()).ok_or(())?;
                if installed.contract() != contract {
                    return Err(());
                }
                let field = WorthQueryOperationFieldTouchScope::new(
                    binding.clone(),
                    entity.clone(),
                    installed,
                    field_path.clone(),
                );
                Ok(
                    if matches!(
                        scope,
                        WorthQueryPortableOperationTouchScope::InitializeField { .. }
                    ) {
                        WorthQueryOperationTouchScope::InitializeField(field)
                    } else {
                        WorthQueryOperationTouchScope::WriteField(field)
                    },
                )
            }
            WorthQueryPortableOperationTouchScope::LinkRelation {
                relation, from, to, ..
            } => Ok(WorthQueryOperationTouchScope::LinkRelation(
                WorthQueryOperationRelationTouchScope::new(
                    binding.clone(),
                    relation.clone(),
                    from.clone(),
                    to.clone(),
                ),
            )),
            WorthQueryPortableOperationTouchScope::UnlinkRelation {
                relation, from, to, ..
            } => Ok(WorthQueryOperationTouchScope::UnlinkRelation(
                WorthQueryOperationRelationTouchScope::new(
                    binding.clone(),
                    relation.clone(),
                    from.clone(),
                    to.clone(),
                ),
            )),
        })
        .collect::<Result<Vec<_>, ()>>()?;
    let count = scopes.len();
    let contract = if scopes.is_empty() {
        WorthQueryOperationTouchContract::NotRequired
    } else {
        WorthQueryOperationTouchContract::Declared {
            graph_roles: vec!["primary".to_owned()],
            scopes,
        }
    };
    Ok((contract, count))
}

#[cfg(test)]
mod tests;

use super::*;
pub(super) fn validate(
    definition: &ErasedApplicationQueryDefinition,
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    let Some(selection) = definition.component_selection() else {
        return Ok(());
    };
    let carrier = members.iter().find_map(|member| match member {
        ApplicationSchemaMember::ComponentSet { definition: set }
            if set.name() == selection.set() && set.member() == selection.member() =>
        {
            Some(set.member())
        }
        ApplicationSchemaMember::DerivedComponentSet { definition: set }
            if set.name == selection.set() && set.member.name() == selection.member() =>
        {
            set.member.entity().or_else(|| {
                members.iter().find_map(|member| match member {
                    ApplicationSchemaMember::ProjectedMemberDomain { definition: domain }
                        if domain.parts().domain == selection.member() =>
                    {
                        Some(domain.parts().carrier.as_str())
                    }
                    _ => None,
                })
            })
        }
        _ => None,
    });
    if carrier == Some(definition.root_entity()) {
        Ok(())
    } else {
        Err(ApplicationSchemaDeclarationDenial::InvalidApplicationQuery)
    }
}

#[cfg(test)]
mod tests;

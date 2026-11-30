use super::ApplicationOperationComponentReadMeaning;
use crate::application_schema::{
    ApplicationSchemaDeclarationDenial as Denial, ApplicationSchemaMember as Member,
};

pub(in crate::application_schema) fn validate_identifiers(
    meaning: &ApplicationOperationComponentReadMeaning,
) -> Result<(), Denial> {
    for name in [
        meaning.operation(),
        meaning.set(),
        meaning.root(),
        meaning.member(),
    ] {
        super::super::identifier_validation::validate_simple_identifier(name)?;
    }
    Ok(())
}

pub(in crate::application_schema) fn validate_closure(
    meaning: &ApplicationOperationComponentReadMeaning,
    members: &[Member],
) -> Result<(), Denial> {
    let terminal = members.iter().find_map(|member| match member {
        Member::ComponentSet { definition }
            if definition.name() == meaning.set() && definition.member() == meaning.member() =>
        {
            Some(definition.member())
        }
        Member::DerivedComponentSet { definition }
            if definition.name == meaning.set() && definition.member.name() == meaning.member() =>
        {
            definition.member.entity().or_else(|| {
                members.iter().find_map(|member| match member {
                    Member::ProjectedMemberDomain { definition }
                        if definition.parts().domain == meaning.member() =>
                    {
                        Some(definition.parts().carrier.as_str())
                    }
                    _ => None,
                })
            })
        }
        _ => None,
    });
    let mut mutation_scopes = members.iter().filter_map(|member| match member {
        Member::ApplicationMutation { description }
            if description.operation() == meaning.operation() =>
        {
            Some(description.scope().entity.as_str())
        }
        _ => None,
    });
    // An operation no mutation binds is read only. Its admitted root must still
    // be this one before any component is issued.
    let operation_matches = match mutation_scopes.next() {
        Some(scope) => scope == meaning.root() || mutation_scopes.any(|scope| scope == meaning.root()),
        None => members.iter().any(|member| {
            matches!(member, Member::Operation { operation, .. } if operation == meaning.operation())
        }),
    };
    let paths = meaning.paths();
    if terminal.is_none()
        || !operation_matches
        || paths.is_empty()
        || !paths.windows(2).all(|pair| pair[0] < pair[1])
        || paths.iter().any(|path| {
            path.start_entity() != meaning.root()
                || Some(path.terminal_entity()) != terminal
                || path.steps().iter().any(|step| {
                    step.source_kind()
                        != crate::application_query::ApplicationQueryRootPathSourceKind::Stored
                })
                || !super::super::root_path_closure::is_closed(path, members)
        })
    {
        return Err(Denial::InvalidOperationComponentRead);
    }
    Ok(())
}

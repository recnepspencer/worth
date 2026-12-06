//! Whole-record authority derives its columns and case transitions from membership.
use super::FragmentCatalog;
use crate::application_schema::fragment::{
    optional_record_edit::optional_record_fields, Aspect, ColumnKey, Entity, Fragment, In,
    OptionalRecordColumn, Record, RecordFieldDefinition,
};
use crate::application_schema::{
    ApplicationOperationDecisionReadTarget as ReadTarget,
    ApplicationOperationProgramTarget as WriteTarget, ApplicationOperationRef,
    ApplicationSchemaDeclarationBuilder as Builder, ApplicationSchemaDeclarationDenial as Denial,
    ApplicationSchemaMember as Member,
};
use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};
mod declared;
mod membership;
#[cfg(test)]
use crate::application_schema::schema_member::decision_read_comparisons as comparison_observation;
use membership::{insert, insert_global, member_key};
#[cfg(test)]
mod cost;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct RecordAccess {
    operation: String,
    fragment: TypeId,
    entity: TypeId,
    marker: TypeId,
    kind: RecordAccessKind,
    path: String,
    optional_record: Option<(&'static str, TypeId)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum RecordAccessKind {
    Read,
    Write,
    RemoveGroup,
}

impl<S> Builder<S> {
    /// Grants the columns of one optional record occurrence for atomic replacement.
    pub fn operation_write_optional_record<O, I, K>(
        mut self,
        operation: ApplicationOperationRef<S, O, I>,
        _: OptionalRecordColumn<K>,
    ) -> Self
    where
        K: ColumnKey,
    {
        let mut access =
            RecordAccess::of::<K::Fragment, K::Entity, K::Aspect>(operation.name(), true);
        access.path.push('.');
        access.path.push_str(K::PATH);
        access.optional_record = Some((K::PATH, TypeId::of::<K::Value>()));
        self.member_provenance.fragments.access.push(access);
        self
    }

    /// Reads a row or one-of, including the complete case-presence guard.
    pub fn operation_read_record<O, I, F, E, A, EP, AP>(
        mut self,
        operation: ApplicationOperationRef<S, O, I>,
        _: F,
        _: E,
        _: A,
    ) -> Self
    where
        F: Fragment,
        E: Entity,
        A: 'static + In<F::Members, (EP, AP), (F, E)>,
    {
        self.member_provenance
            .fragments
            .access
            .push(RecordAccess::of::<F, E, A>(operation.name(), false));
        self
    }

    /// A case write includes clearing its siblings. Scalar field grants do not.
    pub fn operation_write_record<O, I, F, E, A, EP, AP>(
        mut self,
        operation: ApplicationOperationRef<S, O, I>,
        _: F,
        _: E,
        _: A,
    ) -> Self
    where
        F: Fragment,
        E: Entity,
        A: Aspect + In<F::Members, (EP, AP), (F, E)>,
        F::Bindings: Record<A::Row>,
    {
        self.member_provenance
            .fragments
            .access
            .push(RecordAccess::of::<F, E, A>(operation.name(), true));
        self
    }
}

impl RecordAccess {
    fn of<F: Fragment, E: Entity, A: 'static>(operation: &str, write: bool) -> Self {
        Self {
            operation: operation.to_owned(),
            fragment: TypeId::of::<F>(),
            entity: TypeId::of::<E>(),
            marker: TypeId::of::<A>(),
            kind: if write {
                RecordAccessKind::Write
            } else {
                RecordAccessKind::Read
            },
            path: format!("{}.{}.{}", F::NAME, E::NAME, std::any::type_name::<A>()),
            optional_record: None,
        }
    }
    fn refusal(&self) -> Denial {
        Denial::InvalidRecordMember {
            path: self.path.clone(),
        }
    }
}

pub(in crate::application_schema) fn expand_record_access(
    catalog: &FragmentCatalog,
    requests: &[RecordAccess],
    members: &mut Vec<Member>,
    contributions: &mut [crate::application_schema::contribution::AuthoredApplicationSchemaContribution],
) -> Result<(), Denial> {
    let mut indexed_members = {
        #[cfg(test)]
        let _scope = comparison_observation::enter(comparison_observation::Owner::Global);
        members
            .iter()
            .filter_map(member_key)
            .collect::<BTreeSet<_>>()
    };
    let mut seen = BTreeSet::new();
    for request in requests {
        if !seen.insert(request) {
            return Err(Denial::DuplicateFragmentMember {
                path: request.path.clone(),
            });
        }
        let fragment = catalog
            .definitions
            .get(&request.fragment)
            .ok_or_else(|| request.refusal())?;
        let selected = fragment.aspects.get(&(request.entity, request.marker));
        let group = fragment
            .groups
            .get(&(request.entity, request.marker))
            .or_else(|| {
                fragment
                    .groups
                    .iter()
                    .filter(|((entity, _), _)| *entity == request.entity)
                    .map(|(_, group)| group)
                    .find(|group| {
                        group
                            .cases()
                            .iter()
                            .any(|case| case.marker() == request.marker)
                    })
            });
        let mut expansion = BTreeMap::new();
        if let Some((path, record_type)) = request.optional_record {
            let aspect = selected.ok_or_else(|| request.refusal())?;
            let fields =
                optional_record_fields(aspect, path, record_type).map_err(|_| request.refusal())?;
            columns(&mut expansion, request, fields);
        } else if request.kind == RecordAccessKind::RemoveGroup {
            let group = group
                .filter(|group| group.marker() == request.marker)
                .ok_or_else(|| request.refusal())?;
            for case in group.cases() {
                let aspect = fragment
                    .aspects
                    .get(&(request.entity, case.marker()))
                    .ok_or_else(|| request.refusal())?;
                insert_removal(&mut expansion, request, aspect);
            }
        } else if request.kind == RecordAccessKind::Write {
            // A whole one-of grants every case; one case grants only its own
            // columns. Both clear the cases a transition leaves behind.
            let whole_group = group.is_some_and(|group| group.marker() == request.marker);
            if !whole_group {
                let aspect = selected.ok_or_else(|| request.refusal())?;
                columns(&mut expansion, request, &aspect.fields);
            }
            if let Some(group) = group {
                for case in group
                    .cases()
                    .iter()
                    .filter(|case| case.marker() != request.marker)
                {
                    let sibling = fragment
                        .aspects
                        .get(&(request.entity, case.marker()))
                        .ok_or_else(|| request.refusal())?;
                    if whole_group {
                        columns(&mut expansion, request, &sibling.fields);
                    }
                    insert_removal(&mut expansion, request, sibling);
                }
            }
        } else if let Some(group) = group {
            for case in group.cases() {
                columns(
                    &mut expansion,
                    request,
                    &fragment
                        .aspects
                        .get(&(request.entity, case.marker()))
                        .ok_or_else(|| request.refusal())?
                        .fields,
                );
            }
        } else {
            columns(
                &mut expansion,
                request,
                &selected.ok_or_else(|| request.refusal())?.fields,
            );
        }
        let expansion = expansion.into_values().collect::<Vec<_>>();
        for contribution in contributions.iter_mut() {
            contribution.expand_record(request, &expansion);
        }
        for member in expansion {
            insert_global(&mut indexed_members, members, member);
        }
    }
    // A scalar write also carries the SDK's structural parent column. The
    // declaration never asks its owner to name that column.
    let sources = members.clone();
    for source in sources {
        let derived: Vec<_> = match &source {
            Member::OperationProgram {
                operation,
                target:
                    WriteTarget::InitializeField {
                        entity,
                        aspect,
                        field,
                    }
                    | WriteTarget::Write {
                        entity,
                        aspect,
                        field,
                    },
            } if !catalog.internal_field(
                &crate::application_schema::ApplicationFieldBindingLocus::new(
                    entity, aspect, field,
                ),
            ) =>
            {
                catalog
                    .presence_field(entity, aspect)
                    .into_iter()
                    .map(|presence| {
                        let (entity, aspect, field) = (
                            entity.clone(),
                            aspect.clone(),
                            presence.recipe.locus().field().to_owned(),
                        );
                        let target = if matches!(
                            source,
                            Member::OperationProgram {
                                target: WriteTarget::InitializeField { .. },
                                ..
                            }
                        ) {
                            WriteTarget::InitializeField {
                                entity,
                                aspect,
                                field,
                            }
                        } else {
                            WriteTarget::Write {
                                entity,
                                aspect,
                                field,
                            }
                        };
                        Member::OperationProgram {
                            operation: operation.clone(),
                            target,
                        }
                    })
                    .collect()
            }
            Member::OperationDecisionRead {
                operation,
                target:
                    ReadTarget::Field {
                        entity,
                        aspect,
                        field,
                    },
            } if !catalog.internal_field(
                &crate::application_schema::ApplicationFieldBindingLocus::new(
                    entity, aspect, field,
                ),
            ) =>
            {
                catalog
                    .presence_field(entity, aspect)
                    .into_iter()
                    .map(|presence| Member::OperationDecisionRead {
                        operation: operation.clone(),
                        target: ReadTarget::Field {
                            entity: entity.clone(),
                            aspect: aspect.clone(),
                            field: presence.recipe.locus().field().to_owned(),
                        },
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        for member in derived {
            for contribution in contributions.iter_mut() {
                contribution.expand_member(&source, &member);
            }
            insert_global(&mut indexed_members, members, member);
        }
    }
    Ok(())
}

fn insert_removal(
    members: &mut BTreeMap<membership::MemberKey, Member>,
    request: &RecordAccess,
    aspect: &super::AspectDefinition,
) {
    insert(
        members,
        Member::OperationProgram {
            operation: request.operation.clone(),
            target: WriteTarget::RemoveAspect {
                entity: aspect.entity.clone(),
                aspect: aspect.name.clone(),
            },
        },
    );
}

fn columns<'a>(
    members: &mut BTreeMap<membership::MemberKey, Member>,
    request: &RecordAccess,
    fields: impl IntoIterator<Item = &'a RecordFieldDefinition>,
) {
    for field in fields {
        let locus = field.recipe.locus();
        let member = if request.kind == RecordAccessKind::Write {
            Member::OperationProgram {
                operation: request.operation.clone(),
                target: WriteTarget::Write {
                    entity: locus.entity().to_owned(),
                    aspect: locus.aspect().to_owned(),
                    field: locus.field().to_owned(),
                },
            }
        } else {
            Member::OperationDecisionRead {
                operation: request.operation.clone(),
                target: ReadTarget::Field {
                    entity: locus.entity().to_owned(),
                    aspect: locus.aspect().to_owned(),
                    field: locus.field().to_owned(),
                },
            }
        };
        insert(members, member);
    }
}

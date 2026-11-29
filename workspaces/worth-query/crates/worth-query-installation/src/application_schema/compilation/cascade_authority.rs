//! An operation that deletes an owner holds explicit authority over its cascade.
use std::collections::{BTreeMap, BTreeSet};
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationProgramTarget as Target, ApplicationRelationDeletionPolicy as Deletion,
    ApplicationSchemaMember as Member,
};

/// Authority one deleting operation does not declare for its own cascade.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryCascadeAuthorityGap {
    pub operation: String,
    /// The relation the cascade follows or removes without authority.
    pub relation: String,
    pub missing: WorthQueryCascadeAuthority,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryCascadeAuthority {
    Deletes { entity: String },
    Unlinks { relation: String },
}

struct OwnedEdge<'a> {
    relation: &'a str,
    child: &'a str,
}

/// The deletions and unlinks every operation declares.
#[derive(Default)]
struct DeclaredAuthority<'a> {
    deletes: BTreeMap<&'a str, BTreeSet<&'a str>>,
    unlinks: BTreeSet<(&'a str, &'a str)>,
}

impl<'a> DeclaredAuthority<'a> {
    fn of(members: &'a [Member]) -> Self {
        let mut declared = Self::default();
        for member in members {
            let Member::OperationProgram { operation, target } = member else {
                continue;
            };
            match target {
                Target::Delete { entity } => {
                    declared
                        .deletes
                        .entry(operation)
                        .or_default()
                        .insert(entity);
                }
                Target::Unlink { relation, .. } => {
                    declared.unlinks.insert((operation, relation));
                }
                _ => {}
            }
        }
        declared
    }

    fn missing_unlink(
        &self,
        operation: &str,
        relation: &str,
    ) -> Option<WorthQueryCascadeAuthority> {
        (!self.unlinks.contains(&(operation, relation))).then(|| {
            WorthQueryCascadeAuthority::Unlinks {
                relation: relation.to_owned(),
            }
        })
    }
}

/// Every operation deleting an owner must itself declare `deletes` for each
/// transitively owned child kind and `unlinks` for each owned relation. A
/// restricting relation between two kinds of one closure can hold an edge the
/// cascade must remove, so it needs `unlinks` too.
pub(super) fn validate(members: &[Member]) -> Result<(), WorthQueryCascadeAuthorityGap> {
    let owned = cascading_relations(members);
    if owned.is_empty() {
        return Ok(());
    }
    let declared = DeclaredAuthority::of(members);
    for (operation, entities) in &declared.deletes {
        let cascade = closure(&owned, entities);
        let gap = owned_gap(&declared, operation, entities, &cascade)
            .or_else(|| restricting_gap(members, &declared, operation, entities, &cascade));
        if let Some((relation, missing)) = gap {
            return Err(WorthQueryCascadeAuthorityGap {
                operation: (*operation).to_owned(),
                relation: relation.to_owned(),
                missing,
            });
        }
    }
    Ok(())
}

type Gap<'a> = Option<(&'a str, WorthQueryCascadeAuthority)>;

fn owned_gap<'a>(
    declared: &DeclaredAuthority<'_>,
    operation: &str,
    entities: &BTreeSet<&str>,
    cascade: &[&OwnedEdge<'a>],
) -> Gap<'a> {
    cascade.iter().find_map(|edge| {
        let missing = if entities.contains(edge.child) {
            declared.missing_unlink(operation, edge.relation)?
        } else {
            WorthQueryCascadeAuthority::Deletes {
                entity: edge.child.to_owned(),
            }
        };
        Some((edge.relation, missing))
    })
}

fn restricting_gap<'a>(
    members: &'a [Member],
    declared: &DeclaredAuthority<'_>,
    operation: &str,
    entities: &BTreeSet<&str>,
    cascade: &[&OwnedEdge<'_>],
) -> Gap<'a> {
    restricting_relations(members).find_map(|(relation, from, to)| {
        let inside = entities.contains(from)
            && entities.contains(to)
            && cascade
                .iter()
                .any(|edge| edge.child == from || edge.child == to);
        if !inside {
            return None;
        }
        Some((relation, declared.missing_unlink(operation, relation)?))
    })
}

/// Relations whose live edges refuse an endpoint's deletion unless removed.
fn restricting_relations(members: &[Member]) -> impl Iterator<Item = (&str, &str, &str)> {
    members.iter().filter_map(|member| match member {
        Member::Relation {
            relation,
            from,
            to,
            integrity,
        } if matches!(
            integrity.deletion,
            Deletion::RejectDeleteWithLiveRelations
                | Deletion::RequireRelationDeletionInSameCommit
        ) =>
        {
            Some((relation.as_str(), from.as_str(), to.as_str()))
        }
        _ => None,
    })
}

fn cascading_relations(members: &[Member]) -> BTreeMap<&str, Vec<OwnedEdge<'_>>> {
    let mut owned = BTreeMap::<&str, Vec<OwnedEdge<'_>>>::new();
    for member in members {
        if let Member::Relation {
            relation,
            from,
            to,
            integrity,
        } = member
            && integrity
                .owned
                .as_ref()
                .is_some_and(|ownership| ownership.cascade_delete)
        {
            owned.entry(to).or_default().push(OwnedEdge {
                relation,
                child: from,
            });
        }
    }
    owned
}

/// Declaration admitted the cascade graph as acyclic and single-owner, so the
/// walk visits each owned kind once per deleted ancestor.
fn closure<'a>(
    owned: &'a BTreeMap<&str, Vec<OwnedEdge<'a>>>,
    deleted: &BTreeSet<&'a str>,
) -> Vec<&'a OwnedEdge<'a>> {
    let mut edges = Vec::new();
    let mut visited = BTreeSet::new();
    let mut frontier = deleted.iter().copied().collect::<Vec<_>>();
    while let Some(owner) = frontier.pop() {
        if !visited.insert(owner) {
            continue;
        }
        for edge in owned.get(owner).into_iter().flatten() {
            edges.push(edge);
            frontier.push(edge.child);
        }
    }
    edges
}

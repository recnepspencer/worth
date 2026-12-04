//! Abilities opted in to full materialization (#777): each one's single
//! allow path, kept by name from the declaration, becomes one
//! `AuthorizationPathMaterialization` index at installation. Declaration
//! validation already admitted the shape: single steps, and transitive
//! steps over relations whose closure is no deeper than the step.
use super::WorthQueryPrimaryGraphLayout;
use worth_query_declaration::facade::application_schema::{
    ApplicationAuthorizationTraversalDirection as Direction,
    ApplicationAuthorizationTraversalMode as Mode, ApplicationSchemaMember,
};
use worth_relational::facade::indexes::{
    AuthorizationPathMaterializationDefinition, DerivedIndexDefinition, DerivedIndexId,
    DerivedIndexKind, MaterializedPathStep, MaterializedStepDirection, MaterializedStepMode,
};

#[derive(Clone, Debug, Default)]
pub(super) struct PathMaterializations {
    declared: Vec<MaterializedAbility>,
}

#[derive(Clone, Debug)]
struct MaterializedAbility {
    ability: String,
    index: String,
    max_pairs: u64,
    principal: String,
    /// `(relation, from, to, forward, mode)` in path order, as authored.
    steps: Vec<(String, String, String, bool, Mode)>,
    installed: Option<DerivedIndexId>,
}

/// Every materialized ability of `members` with its single allow path.
pub(super) fn collect(members: &[ApplicationSchemaMember]) -> PathMaterializations {
    let declared = members
        .iter()
        .filter_map(|member| {
            let ApplicationSchemaMember::AbilityMaterialization {
                ability,
                index,
                max_pairs,
            } = member
            else {
                return None;
            };
            let path = members.iter().find_map(|member| match member {
                ApplicationSchemaMember::AbilityPolicy {
                    ability: declared,
                    paths,
                    ..
                } if declared == ability => paths.first(),
                _ => None,
            })?;
            Some(MaterializedAbility {
                ability: ability.clone(),
                index: index.clone(),
                max_pairs: *max_pairs,
                principal: path.principal_entity().to_owned(),
                steps: path
                    .traversals()
                    .iter()
                    .map(|traversal| {
                        (
                            traversal.relation().to_owned(),
                            traversal.from().to_owned(),
                            traversal.to().to_owned(),
                            traversal.direction() == Direction::Forward,
                            traversal.mode(),
                        )
                    })
                    .collect(),
                installed: None,
            })
        })
        .collect();
    PathMaterializations { declared }
}

impl WorthQueryPrimaryGraphLayout {
    /// Install one materialization index per materialized ability.
    pub fn register_path_materializations<E>(
        &mut self,
        mut register: impl FnMut(DerivedIndexDefinition) -> Result<Option<DerivedIndexId>, E>,
    ) -> Result<(), E> {
        let mut declared = std::mem::take(&mut self.materializations.declared);
        for ability in &mut declared {
            let Some(definition) = self.materialization_definition(ability) else {
                continue;
            };
            ability.installed = register(DerivedIndexDefinition {
                index_id: DerivedIndexId(0),
                name: format!("application-materialization.{}", ability.index),
                kind: DerivedIndexKind::AuthorizationPathMaterialization(definition),
                branch_scoped: true,
                unique_entity_kind: None,
            })?;
        }
        self.materializations.declared = declared;
        Ok(())
    }

    /// The installed materialization of `ability`, if it is materialized.
    pub fn materialization(&self, ability: &str) -> Option<DerivedIndexId> {
        self.materializations
            .declared
            .iter()
            .find(|declared| declared.ability == ability)
            .and_then(|declared| declared.installed)
    }

    /// Each installed materialization: its ability, its declared index name
    /// and its installed index.
    pub fn path_materializations(&self) -> impl Iterator<Item = (&str, &str, DerivedIndexId)> + '_ {
        self.materializations.declared.iter().filter_map(|declared| {
            Some((declared.ability.as_str(), declared.index.as_str(), declared.installed?))
        })
    }

    fn materialization_definition(
        &self,
        ability: &MaterializedAbility,
    ) -> Option<AuthorizationPathMaterializationDefinition> {
        let steps = ability
            .steps
            .iter()
            .map(|(relation, from, to, forward, mode)| {
                let relation = self.relation(relation)?;
                let (from, to) = (self.entity_kind(from)?, self.entity_kind(to)?);
                let (from_kind, to_kind, direction) = if *forward {
                    (from, to, MaterializedStepDirection::Forward)
                } else {
                    (to, from, MaterializedStepDirection::Reverse)
                };
                let mode = match mode {
                    Mode::Single => MaterializedStepMode::Single,
                    Mode::Transitive { include_self, .. } => MaterializedStepMode::Closure {
                        include_self: *include_self,
                    },
                    Mode::All => return None,
                };
                Some(MaterializedPathStep {
                    relation_kind: relation.kind,
                    direction,
                    from_kind,
                    to_kind,
                    mode,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(AuthorizationPathMaterializationDefinition {
            principal_kind: self.entity_kind(&ability.principal)?,
            steps,
            max_pairs: ability.max_pairs,
        })
    }
}

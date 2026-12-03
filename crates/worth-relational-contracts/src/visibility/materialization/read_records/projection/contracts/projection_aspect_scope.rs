use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::OnceLock;
use worth_foundational::facade::{
    AspectKey, AspectMask, AspectMaskLocator, CanonicalFieldPath, FieldKey, LocatorAuthority,
    ProjectionMask,
};

use super::projection_mask_basis::{
    prepare_projection_mask_for_canonical_basis, ProjectionMaskCanonicalBasis,
};

/// An immutable, canonically ordered set of projection requirements. Clones
/// share one allocation; the empty scope holds none.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ProjectionAspectScope {
    aspects: Option<std::sync::Arc<[ProjectionAspectRequirement]>>,
}

impl std::fmt::Debug for ProjectionAspectScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectionAspectScope")
            .field("aspects", &self.requirements())
            .finish()
    }
}

#[derive(Debug)]
pub struct ProjectionAspectRequirement {
    aspect_key: AspectKey,
    mask: AspectMask<ProjectionMask>,
    locator: AspectMaskLocator<ProjectionMask>,
    mask_basis: OnceLock<Option<ProjectionMaskCanonicalBasis>>,
}

impl Clone for ProjectionAspectRequirement {
    fn clone(&self) -> Self {
        let mask_basis = OnceLock::new();
        if let Some(basis) = self.mask_basis.get() {
            let _ = mask_basis.set(basis.clone());
        }
        Self {
            aspect_key: self.aspect_key.clone(),
            mask: self.mask.clone(),
            locator: self.locator.clone(),
            mask_basis,
        }
    }
}

impl PartialEq for ProjectionAspectRequirement {
    fn eq(&self, other: &Self) -> bool {
        self.aspect_key == other.aspect_key
            && self.mask == other.mask
            && self.locator == other.locator
    }
}

impl Eq for ProjectionAspectRequirement {}

impl ProjectionAspectScope {
    /// The shared requirement slice (reference counts included) and what each
    /// requirement owns; the empty scope owns nothing.
    pub fn owned_allocation_capacity_bytes(&self) -> usize {
        let slice = self.aspects.as_ref().map_or(0, |aspects| {
            std::alloc::Layout::new::<[usize; 2]>()
                .extend(
                    std::alloc::Layout::array::<ProjectionAspectRequirement>(aspects.len())
                        .expect("a live slice has a valid layout"),
                )
                .expect("a live Arc slice has a valid layout")
                .0
                .pad_to_align()
                .size()
        });
        slice.saturating_add(
            self.requirements()
                .iter()
                .fold(0usize, |total, requirement| {
                    total.saturating_add(requirement.owned_allocation_capacity_bytes())
                }),
        )
    }

    pub fn empty() -> Self {
        Self::default()
    }

    pub fn whole_aspects(aspects: impl IntoIterator<Item = AspectKey>) -> Self {
        Self::from_requirements(
            aspects
                .into_iter()
                .map(ProjectionAspectRequirement::whole_aspect),
        )
    }

    pub fn fields(aspect_key: AspectKey, fields: impl IntoIterator<Item = FieldKey>) -> Self {
        Self::from_requirements([ProjectionAspectRequirement::fields(aspect_key, fields)])
    }

    pub fn from_requirements(
        requirements: impl IntoIterator<Item = ProjectionAspectRequirement>,
    ) -> Self {
        let mut requirements = requirements.into_iter().collect::<Vec<_>>();
        requirements.sort_by(projection_requirement_order);
        requirements.dedup();
        Self {
            aspects: (!requirements.is_empty()).then(|| requirements.into()),
        }
    }

    pub fn requirements(&self) -> &[ProjectionAspectRequirement] {
        self.aspects.as_deref().unwrap_or_default()
    }

    pub fn contains_whole_aspect(&self, aspect_key: &AspectKey) -> bool {
        self.requirements().iter().any(|requirement| {
            requirement.aspect_key == *aspect_key && requirement.mask.is_whole_aspect()
        })
    }

    pub fn contains_field(&self, aspect_key: &AspectKey, field: &FieldKey) -> bool {
        self.requirements().iter().any(|requirement| {
            requirement.aspect_key == *aspect_key
                && !requirement.mask.is_whole_aspect()
                && requirement
                    .mask
                    .paths()
                    .iter()
                    .any(|path| matches!(path.fields(), [single] if single == field))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.aspects.is_none()
    }
}

impl ProjectionAspectRequirement {
    fn owned_allocation_capacity_bytes(&self) -> usize {
        let basis_bytes = self
            .mask_basis
            .get()
            .and_then(Option::as_ref)
            .map_or(0, |basis| {
                basis
                    .payload()
                    .owned_allocation_capacity_bytes()
                    .saturating_add(
                        basis
                            .basis()
                            .basis()
                            .value()
                            .owned_allocation_capacity_bytes(),
                    )
            });
        self.aspect_key
            .owned_allocation_capacity_bytes()
            .saturating_add(self.mask.owned_allocation_capacity_bytes())
            .saturating_add(self.locator.owned_allocation_capacity_bytes())
            .saturating_add(basis_bytes)
    }

    pub fn whole_aspect(aspect_key: AspectKey) -> Self {
        Self::new(aspect_key, AspectMask::<ProjectionMask>::whole_aspect())
    }

    pub fn fields(aspect_key: AspectKey, fields: impl IntoIterator<Item = FieldKey>) -> Self {
        Self::new(
            aspect_key,
            AspectMask::new(fields.into_iter().map(CanonicalFieldPath::single)),
        )
    }

    pub fn aspect_key(&self) -> &AspectKey {
        &self.aspect_key
    }

    pub fn mask(&self) -> &AspectMask<ProjectionMask> {
        &self.mask
    }

    pub fn locator(&self) -> &AspectMaskLocator<ProjectionMask> {
        &self.locator
    }

    pub fn mask_basis(&self) -> Option<&ProjectionMaskCanonicalBasis> {
        self.mask_basis
            .get_or_init(|| prepare_projection_mask_for_canonical_basis(&self.aspect_key, &self.mask))
            .as_ref()
    }

    fn new(aspect_key: AspectKey, mask: AspectMask<ProjectionMask>) -> Self {
        let locator =
            AspectMaskLocator::projection(LocatorAuthority::Projected, aspect_key.clone(), &mask);
        Self {
            aspect_key,
            mask,
            locator,
            mask_basis: OnceLock::new(),
        }
    }
}

impl Serialize for ProjectionAspectScope {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        ProjectionAspectScopeWire::from(self).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ProjectionAspectScope {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        ProjectionAspectScopeWire::deserialize(deserializer).map(Self::from)
    }
}

#[derive(Serialize, Deserialize)]
struct ProjectionAspectScopeWire {
    requirements: Vec<ProjectionAspectRequirementWire>,
}

#[derive(Serialize, Deserialize)]
struct ProjectionAspectRequirementWire {
    aspect_key: AspectKey,
    fields: Vec<FieldKey>,
}

impl From<&ProjectionAspectScope> for ProjectionAspectScopeWire {
    fn from(scope: &ProjectionAspectScope) -> Self {
        Self {
            requirements: scope
                .requirements()
                .iter()
                .map(ProjectionAspectRequirementWire::from)
                .collect(),
        }
    }
}

impl From<&ProjectionAspectRequirement> for ProjectionAspectRequirementWire {
    fn from(requirement: &ProjectionAspectRequirement) -> Self {
        Self {
            aspect_key: requirement.aspect_key().clone(),
            fields: requirement
                .mask()
                .paths()
                .iter()
                .flat_map(|path| path.fields().iter().cloned())
                .collect(),
        }
    }
}

impl From<ProjectionAspectScopeWire> for ProjectionAspectScope {
    fn from(wire: ProjectionAspectScopeWire) -> Self {
        ProjectionAspectScope::from_requirements(wire.requirements.into_iter().map(|requirement| {
            if requirement.fields.is_empty() {
                ProjectionAspectRequirement::whole_aspect(requirement.aspect_key)
            } else {
                ProjectionAspectRequirement::fields(requirement.aspect_key, requirement.fields)
            }
        }))
    }
}

fn projection_requirement_order(
    left: &ProjectionAspectRequirement,
    right: &ProjectionAspectRequirement,
) -> std::cmp::Ordering {
    left.aspect_key
        .cmp(&right.aspect_key)
        .then_with(|| mask_order(&left.mask, &right.mask))
}

/// Orders masks as their dotted path texts, without spelling them: a whole
/// aspect (no paths) first, then path by path, then the shorter path list.
fn mask_order(
    left: &AspectMask<ProjectionMask>,
    right: &AspectMask<ProjectionMask>,
) -> std::cmp::Ordering {
    let (left, right) = (ordered_paths(left), ordered_paths(right));
    left.iter()
        .zip(right)
        .map(|(left, right)| dotted_path_bytes(left).cmp(dotted_path_bytes(right)))
        .find(|ordering| ordering.is_ne())
        .unwrap_or_else(|| left.len().cmp(&right.len()))
}

fn ordered_paths(mask: &AspectMask<ProjectionMask>) -> &[CanonicalFieldPath] {
    if mask.is_whole_aspect() {
        &[]
    } else {
        mask.paths()
    }
}

fn dotted_path_bytes(path: &CanonicalFieldPath) -> impl Iterator<Item = u8> + '_ {
    path.fields().iter().enumerate().flat_map(|(index, field)| {
        (index > 0)
            .then_some(b'.')
            .into_iter()
            .chain(field.as_str().bytes())
    })
}

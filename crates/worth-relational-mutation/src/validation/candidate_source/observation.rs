//! Reborrow staged roots through the actual rule observation, never proposal numbers.
use crate::contracts::validation::candidate_source::program::{
    ManagedIndexSourceProgramFieldsPort as _, ManagedIndexSourceProgramOwnerPort as _,
};
use std::sync::Arc;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisFieldsPort as _;
use worth_relational_branch::internal_port::validation::candidate_source::image::ManagedIndexBranchImageOwnerPort as _;

use crate::contracts::derived_relation::definition::DerivedRelationDenial as Definition;
use crate::contracts::derived_relation::read_denial::DerivedRelationReadDenial;
use crate::contracts::identity::data::record_ids::EntityId;
use crate::validation::custom_rule::structural_views::StructuralRelationView;
use crate::validation::engine::InvariantSourceAffinity;

use super::preparation::{RootPayload, SourceViews};
use super::{
    ManagedIndexSourceAvailability, ManagedIndexSourcePreparationDenial as Denial,
    ManagedIndexSourceProgram, ManagedIndexSourceProjection, ManagedIndexSourceRows,
};

/// Retained data/support for one exact invocation. No request or loan is retained.
pub struct PreparedManagedIndexSourceRead {
    program: ManagedIndexSourceProgram,
    scope: EntityId,
    before: InvariantSourceAffinity,
    after: InvariantSourceAffinity,
    committed: Option<RootPayload>,
    proposed: Option<RootPayload>,
    availability: ManagedIndexSourceAvailability,
    committed_available: bool,
    /// The retained declaration set proves program membership.
    sources: Arc<[ManagedIndexSourceProgram]>,
    /// Positions of the program and root in the observation's prepared Sources.
    root: RootOrigin,
}

enum RootOrigin {
    Staged([usize; 2]),
    Unchanged(u64),
}

/// The payload and Source views are borrowed together under the current audience.
pub struct ManagedIndexSourceRead<'a> {
    prepared: &'a PreparedManagedIndexSourceRead,
    interpretation: Arc<super::NativeManagedSourceInterpretation>,
    views: SourceViews<'a>,
}

impl PreparedManagedIndexSourceRead {
    pub const fn scope(&self) -> EntityId {
        self.scope
    }
    pub(crate) fn require_invocation(
        &self,
        scope: Option<EntityId>,
        sources: &Arc<[ManagedIndexSourceProgram]>,
    ) -> Result<(), Denial> {
        if Arc::ptr_eq(&self.sources, sources) && scope.is_none_or(|scope| self.scope == scope) {
            Ok(())
        } else if !sources.contains(&self.program) {
            Err(Definition::OutsideDeclaredAccess.into())
        } else {
            Err(Denial::ForeignSource)
        }
    }
}

impl ManagedIndexSourceRead<'_> {
    pub fn read_budget(&self) -> crate::validation::custom_rule::CustomInvariantReadBudget<'_> {
        self.views.after.read_budget()
    }
    pub fn committed_root(&self) -> Result<&(dyn std::any::Any + Send + Sync), Denial> {
        if !self.prepared.committed_available {
            return Err(Denial::RootUnavailable);
        }
        self.prepared
            .committed
            .as_deref()
            .ok_or(Denial::RootUnavailable)
    }

    pub fn proposed_root(&self) -> Result<&(dyn std::any::Any + Send + Sync), Denial> {
        self.prepared
            .proposed
            .as_deref()
            .ok_or(Denial::RootUnavailable)
    }

    /// Describes physical publication; a logical suspended root is not public Ready.
    pub const fn physical_availability(&self) -> ManagedIndexSourceAvailability {
        self.prepared.availability
    }

    pub fn committed(&self) -> Result<ManagedIndexSourceRows<'_>, Denial> {
        if !self.prepared.committed_available {
            return Err(Denial::RootUnavailable);
        }
        Ok(self.rows(true))
    }

    pub fn proposed(&self) -> ManagedIndexSourceRows<'_> {
        self.rows(false)
    }

    /// The provider owner's exact delta for this scope and proposal, on one
    /// side (committed when `before`): rows whose materialized entry left or
    /// changed, or entered or changed, in the invariant's logical
    /// observation. Borrowed from this observation's own draft at the
    /// prepared coordinate, O(1). Crate-private: only the planner's
    /// preparation-time loan reaches it, never evaluation.
    pub(crate) fn changed_members(&self, before: bool) -> Result<&[EntityId], Denial> {
        if before && !self.prepared.committed_available {
            return Err(Denial::RootUnavailable);
        }
        let RootOrigin::Staged([program, root]) = self.prepared.root else {
            return Ok(&[]);
        };
        let root = self
            .interpretation
            .prepared
            .get()
            .and_then(|staged| staged.programs.get(program))
            .filter(|source| source.program == self.prepared.program)
            .and_then(|source| source.roots.get(root))
            .filter(|root| root.scope == self.prepared.scope)
            .ok_or(Denial::ForeignSource)?;
        Ok(root.changes.side(before))
    }

    fn rows(&self, before: bool) -> ManagedIndexSourceRows<'_> {
        ManagedIndexSourceRows {
            scope: self.prepared.scope,
            projection: ManagedIndexSourceProjection {
                program: &self.prepared.program,
                backing: super::projection::SourceProjectionBacking::Invariant {
                    relations: if before {
                        &self.views.before
                    } else {
                        &self.views.after
                    },
                    aspects: if before {
                        &self.views.before_fields
                    } else {
                        &self.views.after_fields
                    },
                    audience: self.prepared.program.owner_field_0().issuer.admit(),
                    interpretation: &self.interpretation,
                    inverse_membership: None,
                    before,
                },
            },
        }
    }
}

pub fn prepare(
    program: &ManagedIndexSourceProgram,
    scope: EntityId,
    dispatched: bool,
    sources: &Arc<[ManagedIndexSourceProgram]>,
    committed: &StructuralRelationView<'_>,
    proposed: &StructuralRelationView<'_>,
) -> Result<PreparedManagedIndexSourceRead, Denial> {
    let (owner, before, after) = association(program, committed, proposed, dispatched)?;
    let prepared = owner.prepared.get().ok_or(Denial::IncompletePreparation)?;
    let budget = proposed.read_budget();
    if !dispatched {
        budget
            .checkpoint(prepared.programs.len() as u64)
            .map_err(DerivedRelationReadDenial::Structural)?;
    }
    let mut staged = None;
    if let Some((program_at, source)) = prepared
        .programs
        .iter()
        .enumerate()
        .find(|(_, source)| source.program == *program)
    {
        let levels = u64::from(usize::BITS - source.roots.len().max(1).leading_zeros());
        budget
            .checkpoint(levels)
            .map_err(DerivedRelationReadDenial::Structural)?;
        if let Ok(root_at) = source.roots.binary_search_by_key(&scope, |root| root.scope) {
            staged = Some((
                &source.roots[root_at],
                RootOrigin::Staged([program_at, root_at]),
            ));
        }
    }
    let committed_available =
        owner.home_target_step.is_none() && owner.physical_basis().materialization_is_complete();
    let (committed, proposed_root, availability, root) = match staged {
        Some((root, origin)) => (
            root.committed.clone(),
            root.proposed.clone(),
            root.availability,
            origin,
        ),
        None if !dispatched && committed_available && owner.materialization_mode().is_none() => {
            let (payload, generation) = unchanged_root(&owner, program, scope, budget)?;
            (
                Some(payload.clone()),
                Some(payload),
                ManagedIndexSourceAvailability::Available,
                RootOrigin::Unchanged(generation),
            )
        }
        None if dispatched => return Err(Denial::ForeignSource),
        None => return Err(Denial::RootUnavailable),
    };
    proposed
        .read_budget()
        .claim_retained(size_of::<PreparedManagedIndexSourceRead>() as u64)
        .map_err(DerivedRelationReadDenial::Structural)?;
    Ok(PreparedManagedIndexSourceRead {
        program: program.clone(),
        scope,
        before,
        after,
        committed,
        proposed: proposed_root,
        availability,
        committed_available,
        sources: Arc::clone(sources),
        root,
    })
}

/// Complete union comes from the staged Native program set, never public roots
/// or an application's initiating scope. Retired scopes are cleanup-only.
pub fn scopes(
    programs: &[ManagedIndexSourceProgram],
    committed: &StructuralRelationView<'_>,
    proposed: &StructuralRelationView<'_>,
) -> Result<Vec<EntityId>, Denial> {
    let mut scopes = std::collections::BTreeSet::new();
    for program in programs {
        let (owner, _, _) = association(program, committed, proposed, true)?;
        let prepared = owner.prepared.get().ok_or(Denial::IncompletePreparation)?;
        let Some(source) = prepared
            .programs
            .iter()
            .find(|source| source.program == *program)
        else {
            continue;
        };
        for scope in source.closure.scopes.keys() {
            proposed
                .read_budget()
                .checkpoint(1)
                .map_err(DerivedRelationReadDenial::Structural)?;
            match proposed.entity_kind(*scope) {
                Ok(kind) if kind == program.scope_kind() => {
                    proposed
                        .read_budget()
                        .claim_retained(size_of::<EntityId>() as u64)
                        .map_err(DerivedRelationReadDenial::Structural)?;
                    scopes.insert(*scope);
                }
                Err(crate::contracts::validation::data::structural_read::StructuralReadError::RecordUnavailable) => {}
                Ok(_) => return Err(Denial::ForeignSource),
                Err(cause) => {
                    return Err(DerivedRelationReadDenial::Structural(
                        proposed.read_budget().refusal(cause),
                    )
                    .into())
                }
            }
        }
    }
    Ok(scopes.into_iter().collect())
}

pub fn read<'a>(
    prepared: &'a PreparedManagedIndexSourceRead,
    views: SourceViews<'a>,
    dispatched: bool,
) -> Result<ManagedIndexSourceRead<'a>, Denial> {
    let (interpretation, before, after) =
        association(&prepared.program, &views.before, &views.after, dispatched)?;
    if let RootOrigin::Unchanged(generation) = prepared.root
        && generation != interpretation.current_registration_generation()?
    {
        return Err(Denial::ForeignSource);
    }
    if before != prepared.before || after != prepared.after {
        return Err(DerivedRelationReadDenial::from(Definition::ForeignObservation).into());
    }
    Ok(ManagedIndexSourceRead {
        prepared,
        views,
        interpretation,
    })
}

/// No public constructor supplies this association. The views were minted by
/// Native from the actual observation and its strong applied-draft owner.
fn association(
    program: &ManagedIndexSourceProgram,
    committed: &StructuralRelationView<'_>,
    proposed: &StructuralRelationView<'_>,
    dispatched: bool,
) -> Result<
    (
        Arc<super::NativeManagedSourceInterpretation>,
        InvariantSourceAffinity,
        InvariantSourceAffinity,
    ),
    Denial,
> {
    let before = &committed
        .structural_source
        .as_ref()
        .ok_or(Denial::ForeignSource)?
        .1;
    let after = &proposed
        .structural_source
        .as_ref()
        .ok_or(Denial::ForeignSource)?
        .1;
    let proposal = after.proposal.as_ref().ok_or(Denial::ForeignSource)?;
    let owner = proposal
        .source_interpretation()
        .ok_or(Denial::ForeignSource)?;
    owner.require_current_registration()?;
    if !before.committed
        || after.committed
        || before.observation != after.observation
        || before.proposal.as_ref() != Some(proposal)
        || before.version != owner.physical_basis().observation().version_id()
        || after.version
            != owner
                .suspension_source_version()
                .unwrap_or(owner.proposed_version())
        || proposal.proposed_version_id() != owner.proposed_version()
    {
        return Err(Denial::ForeignSource);
    }
    // A target program has no predecessor installation. Both real observation
    // affinities remain checked above; only the proposed target may admit its
    // definition. Committed target reads explicitly remain unavailable.
    for view in [committed, proposed]
        .into_iter()
        .skip(usize::from(owner.home_target_step.is_some()))
    {
        if !dispatched {
            for kind in [program.scope_kind(), program.row_kind()] {
                view.require_entity_kind(kind)
                    .map_err(|_| Definition::OutsideDeclaredAccess)?;
            }
        }
        for path in program.paths() {
            view.require_derived_relation(path)?;
            if dispatched {
                view.require_derived_change_access(path).map_err(|cause| {
                    DerivedRelationReadDenial::Structural(view.read_budget().refusal(cause))
                })?;
            }
        }
        view.read_budget()
            .check_live()
            .map_err(DerivedRelationReadDenial::Structural)?;
    }
    Ok((owner, before.clone(), after.clone()))
}

// The complete staged roster proved irrelevance. Reuse only ready material
// from the exact selected physical basis and active provider registration.
fn unchanged_root(
    owner: &super::NativeManagedSourceInterpretation,
    program: &ManagedIndexSourceProgram,
    scope: EntityId,
    budget: crate::validation::custom_rule::CustomInvariantReadBudget<'_>,
) -> Result<(RootPayload, u64), Denial> {
    let basis = owner.physical_basis();
    let generation = owner.current_registration_generation()?;
    let image = basis
        .owner_inner()
        .root
        .managed_source_image
        .for_branch(basis.identity().branch_id())
        .ok_or(Denial::RootUnavailable)?;
    let roots = image.selected_source_image()?.history_directory();
    budget
        .checkpoint(super::history_material::source_lookup_work(program, roots.len())? as u64)
        .map_err(DerivedRelationReadDenial::Structural)?;
    if image
        .history_owner()
        .is_none_or(|owner| owner.generation != generation)
    {
        return Err(Denial::ForeignSource);
    }
    roots
        .selected(program, scope)?
        .filter(|root| root.physical_availability() == ManagedIndexSourceAvailability::Available)
        .and_then(|root| root.payload().cloned())
        .map(|payload| (payload, generation))
        .ok_or(Denial::RootUnavailable)
}

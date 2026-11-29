//! Logical successor order and Native persistent identity share one real source.
use super::super::{
    WorthQueryApplicationInvariantDerivedRelationBinding as Binding,
    WorthQueryInvariantAccessDenial as Denial, WorthQueryInvariantAccessDenialKind as Kind,
};
use super::derived_aggregate::DerivedAggregate;
use super::{
    WorthQueryApplicationInvariantGraphMember as Member,
    WorthQueryApplicationInvariantReadView as View,
};
use crate::domain_computation::primary_graph::aggregate_identity::WorthQueryAggregateIdentity as Identity;
use worth_relational::facade::{
    runtime::{DerivedRelationReadShape as Shape, PreparedDerivedRelationRead as Prepared},
    schema::NativeMemberKey as Key,
};

/// One genuine derived permutation; members are in successor order from its least key.
pub struct WorthQueryApplicationInvariantDerivedOrbit<S, R, M> {
    members: Vec<Member<S, M>>,
    identity: Identity<S, R>,
    _aggregate: DerivedAggregate,
    _component: Prepared,
    _successors: Prepared,
}
impl<S, R, M> WorthQueryApplicationInvariantDerivedOrbit<S, R, M> {
    pub fn identity(&self) -> &Identity<S, R> {
        &self.identity
    }
    pub fn len(&self) -> usize {
        self.members.len()
    }
    pub fn is_empty(&self) -> bool {
        false
    }
    pub fn members(&self) -> &[Member<S, M>] {
        &self.members
    }
    pub fn member(&self, index: usize) -> Option<&Member<S, M>> {
        self.members.get(index)
    }
}
impl<S> View<'_, S> {
    /// Source proof precedes identity acquisition; physical support count is
    /// deliberately unrelated to the number of logical successor steps.
    pub fn derived_orbit<R, M>(
        &self,
        binding: &Binding<S, R, M, M>,
        member: &Member<S, M>,
    ) -> Result<WorthQueryApplicationInvariantDerivedOrbit<S, R, M>, Denial> {
        self.check_binding(&binding.binding_identity)?;
        let definition = binding
            .orbit_definition
            .ok_or_else(|| invalid(Kind::NotOrbitRelation, "declared derived orbit"))?;
        let root = self.check_member(member, &binding.from)?;
        let component =
            self.prepared_derived_source(&binding.definition, root, Shape::Component)?;
        let data = self
            .relations
            .read_prepared_derived_source(&component, Shape::Component)
            .map_err(super::derived_relation::native_denial)?;
        let anchor = data
            .endpoints()
            .first()
            .ok_or_else(|| invalid(Kind::InvalidOrbit, "empty derived orbit"))?;
        // Resolve both frozen interpretations before any aggregate acquisition.
        let successors = self.prepared_derived_source(
            &binding.definition,
            anchor.clone(),
            Shape::Reachable { reverse: false },
        )?;
        let aggregate = self.derived_aggregate(definition, member, &binding.from, || {
            invalid(Kind::WrongEntityKind, "logical orbit member")
        })?;
        let identity = match &aggregate {
            DerivedAggregate::Entity(native) => self.qualified_orbit(
                definition,
                native,
                native.members().map(Into::into),
                &component,
                || anchor.entity() == Some(native.anchor()),
            ),
            DerivedAggregate::Projected(native) => self.qualified_orbit(
                definition,
                native,
                native.members().cloned(),
                &component,
                || anchor == native.anchor(),
            ),
        }?;
        let reached = self
            .relations
            .read_prepared_derived_source(&successors, Shape::Reachable { reverse: false })
            .map_err(super::derived_relation::native_denial)?;
        if reached.endpoints().len() != data.endpoints().len() {
            return Err(invalid(Kind::InvalidOrbit, "derived orbit reachability"));
        }
        for (actual, expected) in reached.endpoints().iter().zip(data.endpoints()) {
            self.orbit_member_comparison(actual)?;
            if actual != expected {
                return Err(invalid(Kind::InvalidOrbit, "derived orbit member set"));
            }
        }
        let steps = self
            .relations
            .read_prepared_derived_steps(&successors, Shape::Reachable { reverse: false })
            .map_err(super::derived_relation::native_denial)?;
        if steps.len() != data.endpoints().len() {
            return Err(invalid(Kind::InvalidOrbit, "derived orbit step count"));
        }
        self.retain_derived_result::<Member<S, M>>(steps.len())?;
        let mut members = Vec::with_capacity(steps.len());
        for (distance, step) in steps.iter().enumerate() {
            self.derived_result_checkpoint()?;
            if step.distance != distance {
                return Err(invalid(Kind::InvalidOrbit, "derived orbit successor order"));
            }
            members.push(self.issue_member(&step.member, &binding.from)?);
        }
        self.derived_result_checkpoint()?;
        Ok(WorthQueryApplicationInvariantDerivedOrbit {
            members,
            identity,
            _aggregate: aggregate,
            _component: component,
            _successors: successors,
        })
    }
    fn qualified_orbit<R, NativeMember>(
        &self,
        definition: worth_foundational::facade::AggregateDefinitionIdentity,
        aggregate: &worth_relational::facade::runtime::AggregateRead<NativeMember>,
        members: impl ExactSizeIterator<Item = Key>,
        prepared: &Prepared,
        matches_anchor: impl FnOnce() -> bool,
    ) -> Result<Identity<S, R>, Denial> {
        self.check_derived_cohort(members, prepared)?;
        if !matches_anchor() || aggregate.definition() != definition {
            return Err(invalid(
                Kind::InvalidOrbit,
                "derived orbit anchor/definition",
            ));
        }
        Ok(Identity::from_invariant_derived_orbit_read(
            aggregate,
            self.binding_identity.clone(),
        ))
    }

    fn orbit_member_comparison(&self, member: &Key) -> Result<(), Denial> {
        let names = super::super::member_name_bytes::member_name_bytes(member)
            .and_then(|n| n.checked_add(1))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| invalid(Kind::WorkBudgetExceeded, "orbit member comparison"))?;
        self.relations
            .read_budget()
            .checkpoint(names)
            .map_err(|cause| Denial::from_native_read(cause, "orbit member comparison"))
    }
}
fn invalid(kind: Kind, subject: &str) -> Denial {
    Denial::new(kind, subject)
}

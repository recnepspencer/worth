use std::sync::Arc;

use super::WorthQueryOperationGraphReadScope as Scope;

/// Slots into one role's immutable scope slice, sorted by field locus and
/// original position. Cloned roles share both the scopes and their slots.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct FieldReadScopeIndex(Option<Arc<[usize]>>);

impl FieldReadScopeIndex {
    pub(super) fn compile(scopes: &[Scope]) -> Self {
        let mut slots = scopes
            .iter()
            .enumerate()
            .filter_map(|(slot, scope)| field_locus(scope).map(|_| slot))
            .collect::<Vec<_>>();
        slots.sort_unstable_by_key(|&slot| (field_locus(&scopes[slot]), slot));
        Self((!slots.is_empty()).then(|| slots.into()))
    }

    /// O(log F + K) for F field scopes in the role and K at this locus.
    pub(super) fn at_locus<'a>(
        &'a self,
        scopes: &'a [Scope],
        entity: &str,
        aspect: &str,
    ) -> impl Iterator<Item = (usize, &'a Scope)> + use<'a> {
        let locus = Some((entity, aspect));
        let slots = self.0.as_deref().unwrap_or_default();
        let first = slots.partition_point(|&slot| field_locus(&scopes[slot]) < locus);
        let matching = &slots[first..];
        let count = matching.partition_point(|&slot| field_locus(&scopes[slot]) == locus);
        matching[..count].iter().map(|&slot| (slot, &scopes[slot]))
    }
}

fn field_locus(scope: &Scope) -> Option<(&str, &str)> {
    match scope {
        Scope::NativeProjection(scope) => {
            Some((scope.entity().semantic_key(), scope.aspect().as_str()))
        }
        Scope::RelationField(scope) => Some((scope.relation().relation(), scope.aspect().as_str())),
        _ => None,
    }
}

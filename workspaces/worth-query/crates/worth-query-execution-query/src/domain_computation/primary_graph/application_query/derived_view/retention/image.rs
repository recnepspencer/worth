use super::*;
use crate::domain_computation::primary_graph::application_query::derived_view::scope::subscriptions;

impl<Value> ViewState<Value> {
    pub(super) fn membership_current(&self) -> bool {
        self.recipe
            .as_ref()
            .zip(self.membership_recipe.as_ref())
            .is_some_and(|(recipe, key)| recipe.is_current(key))
    }

    pub(super) fn entry_current(&self, entry: &RetainedEntry<Value>) -> bool {
        self.recipe
            .as_ref()
            .is_some_and(|recipe| recipe.is_current(&entry.recipe))
    }
}

impl<Value: WorthQueryManagedDerivedValue> ViewState<Value> {
    pub(super) fn replace_image(
        &mut self,
        membership_key: WorthQueryManagedDerivedViewKey,
        mut member_tokens: Option<BTreeMap<EntityId, PreparedMemberBinding>>,
        membership: BTreeSet<ViewDependency>,
        entries: BTreeMap<WorthQueryManagedDerivedViewKey, (Arc<Value>, BTreeSet<ViewDependency>)>,
        mut charged_bytes: usize,
        limits: &ManagedStoragePolicy,
    ) -> Result<(), WorthQueryManagedDerivedViewDenial> {
        if member_tokens.as_ref().is_some_and(|tokens| {
            tokens.len() != entries.len()
                || entries.keys().any(|key| !tokens.contains_key(&key.root()))
        }) {
            return Err(WorthQueryManagedDerivedViewDenial::IncompleteDependencies);
        }
        let mut recipe = self
            .recipe_owner
            .attach_scoped_recipe()
            .map_err(recipe_denial)?;
        let membership_input = member_tokens
            .is_some()
            .then(|| worth_runtime_bridge::facade::BridgeScopedRecipeInput::capture(()));
        let membership_bytes =
            super::storage_quote::dependency_quote::<WorthQueryManagedDerivedViewKey>(&membership)?;
        let membership_scopes = subscriptions(&membership);
        admit_scope_growth(&recipe, &membership_scopes, &mut charged_bytes, limits)?;
        let membership_recipe = recipe
            .insert(membership_scopes, membership_input, Arc::new(()))
            .map_err(recipe_denial)?;
        let replacement = entries
            .into_iter()
            .map(|(key, (value, dependencies))| {
                let member = member_tokens
                    .as_mut()
                    .map(|tokens| {
                        tokens
                            .remove(&key.root())
                            .ok_or(WorthQueryManagedDerivedViewDenial::IncompleteDependencies)
                    })
                    .transpose()?;
                let entry_bytes = super::storage_quote::entry_quote::<
                    WorthQueryManagedDerivedViewKey,
                    Value,
                >(value.as_ref(), &dependencies)?;
                let member_bytes = member.as_ref().map_or(0, |binding| binding.charged_bytes);
                let scopes = subscriptions(&dependencies);
                admit_scope_growth(&recipe, &scopes, &mut charged_bytes, limits)?;
                let node = recipe
                    .insert(scopes, member.map(PreparedMemberBinding::into_input), value)
                    .map_err(recipe_denial)?;
                Ok((
                    key,
                    RetainedEntry {
                        charged_bytes: entry_bytes,
                        member_bytes,
                        recipe: node,
                    },
                ))
            })
            .collect::<Result<BTreeMap<_, _>, WorthQueryManagedDerivedViewDenial>>()?;
        self.recipe = Some(recipe);
        self.membership_recipe = Some(membership_recipe);
        self.membership_key = Some(membership_key);
        self.membership_bytes = membership_bytes;
        self.entries = replacement;
        self.charged_bytes = charged_bytes;
        Ok(())
    }
}

// Scope interning belongs to the recipe's lifetime. Retiring a key releases
// its entry and posting, but the interner can keep that segment for later keys.
fn admit_scope_growth(
    recipe: &BridgeScopedRecipe,
    scopes: &[worth_signal::facade::PartitionSubscription],
    bytes: &mut usize,
    limits: &ManagedStoragePolicy,
) -> Result<(), WorthQueryManagedDerivedViewDenial> {
    use WorthQueryManagedDerivedViewDenial::RetainedBytesExceeded;
    *bytes = recipe
        .scope_interning_growth(scopes)
        .and_then(|growth| bytes.checked_add(growth))
        .filter(|required| !limits.rejects_bytes(*required))
        .ok_or(RetainedBytesExceeded)?;
    Ok(())
}

type MemberInsertion<Value> = (
    WorthQueryManagedDerivedViewKey,
    Value,
    Vec<worth_signal::facade::PartitionSubscription>,
    PreparedMemberBinding,
    usize,
);

impl<Value> ViewState<Value> {
    pub(super) fn update_membership(
        &mut self,
        membership: Vec<worth_signal::facade::PartitionSubscription>,
        removed: Vec<WorthQueryManagedDerivedViewKey>,
        inserted: Vec<MemberInsertion<Value>>,
    ) -> Result<(), WorthQueryManagedDerivedViewDenial> {
        use WorthQueryManagedDerivedViewDenial::IncompleteDependencies;
        let recipe = self.recipe.as_mut().ok_or(IncompleteDependencies)?;
        let membership_key = self
            .membership_recipe
            .as_mut()
            .ok_or(IncompleteDependencies)?;
        for key in removed {
            let entry = self.entries.remove(&key).ok_or(IncompleteDependencies)?;
            recipe.remove_key(&entry.recipe).map_err(recipe_denial)?;
        }
        for (key, value, scopes, member, charged_bytes) in inserted {
            let member_bytes = member.charged_bytes;
            let node = recipe
                .insert(scopes, Some(member.into_input()), Arc::new(value))
                .map_err(recipe_denial)?;
            self.entries.insert(
                key,
                RetainedEntry {
                    recipe: node,
                    charged_bytes,
                    member_bytes,
                },
            );
        }
        recipe
            .settle(membership_key.prepare_output(()), membership)
            .map_err(recipe_denial)?;
        Ok(())
    }
}

pub(super) fn recipe_denial(
    _: worth_signal::facade::SignalError,
) -> WorthQueryManagedDerivedViewDenial {
    WorthQueryManagedDerivedViewDenial::IncompleteDependencies
}

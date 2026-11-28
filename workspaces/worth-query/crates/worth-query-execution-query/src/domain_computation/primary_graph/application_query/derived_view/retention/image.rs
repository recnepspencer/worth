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

impl<Value> ViewState<Value> {
    pub(super) fn replace_image(
        &mut self,
        membership_key: WorthQueryManagedDerivedViewKey,
        mut member_tokens: Option<BTreeMap<EntityId, PreparedMemberBinding>>,
        membership: BTreeSet<ViewDependency>,
        entries: BTreeMap<WorthQueryManagedDerivedViewKey, (Arc<Value>, BTreeSet<ViewDependency>)>,
    ) -> Result<(), WorthQueryManagedDerivedViewDenial> {
        if member_tokens.as_ref().is_some_and(|tokens| {
            tokens.len() != entries.len()
                || entries.keys().any(|key| !tokens.contains_key(&key.root()))
        }) {
            return Err(WorthQueryManagedDerivedViewDenial::IncompleteDependencies);
        }
        let mut recipe = self.recipe_owner.attach_scoped_recipe().map_err(recipe_denial)?;
        let membership_input = member_tokens
            .is_some()
            .then(|| worth_runtime_bridge::facade::BridgeScopedRecipeInput::capture(()));
        let membership_recipe = recipe
            .insert(subscriptions(&membership), membership_input, Arc::new(()))
            .map_err(recipe_denial)?;
        let replacement = entries
            .into_iter()
            .map(|(key, (value, dependencies))| {
                let input = member_tokens
                    .as_mut()
                    .map(|tokens| {
                        tokens
                            .remove(&key.root())
                            .map(PreparedMemberBinding::into_input)
                            .ok_or(WorthQueryManagedDerivedViewDenial::IncompleteDependencies)
                    })
                    .transpose()?;
                let node = recipe
                    .insert(subscriptions(&dependencies), input, value)
                    .map_err(recipe_denial)?;
                Ok((
                    key,
                    RetainedEntry {
                        dependencies,
                        recipe: node,
                    },
                ))
            })
            .collect::<Result<BTreeMap<_, _>, WorthQueryManagedDerivedViewDenial>>()?;
        self.recipe = Some(recipe);
        self.membership_recipe = Some(membership_recipe);
        self.membership_key = Some(membership_key);
        self.membership = membership;
        self.entries = replacement;
        Ok(())
    }
}

pub(super) fn recipe_denial(
    _: worth_signal::facade::SignalError,
) -> WorthQueryManagedDerivedViewDenial {
    WorthQueryManagedDerivedViewDenial::IncompleteDependencies
}

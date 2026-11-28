//! Quote and prepare exact input bindings for the member recipes.

use worth_runtime_bridge::facade::BridgeScopedRecipeInput;

use worth_relational::facade::identity::EntityId;

/// A certified membership row's exact token for admitting an entry query.
/// Token equality is required in addition to entity identity for reuse.
pub trait WorthQueryManagedDerivedMemberToken: Clone + Eq + Send + Sync + 'static {
    fn retained_bytes(&self) -> usize;
}

impl WorthQueryManagedDerivedMemberToken for String {
    fn retained_bytes(&self) -> usize {
        self.capacity()
    }
}

pub struct PreparedMemberBinding {
    input: BridgeScopedRecipeInput,
    pub charged_bytes: usize,
}

impl PreparedMemberBinding {
    pub fn clone_admitted<Member: WorthQueryManagedDerivedMemberToken>(
        value: &Member,
    ) -> Result<Self, super::WorthQueryManagedDerivedViewDenial> {
        let charged_bytes = Self::clone_quote(value)?;
        Ok(Self {
            input: BridgeScopedRecipeInput::capture(value.clone()),
            charged_bytes,
        })
    }

    pub fn clone_quote<Member: WorthQueryManagedDerivedMemberToken>(
        value: &Member,
    ) -> Result<usize, super::WorthQueryManagedDerivedViewDenial> {
        std::mem::size_of::<Member>()
            .checked_add(value.retained_bytes())
            .and_then(|n| {
                n.checked_add(std::mem::size_of::<EntityId>() + 4 * std::mem::size_of::<usize>())
            })
            .ok_or(super::WorthQueryManagedDerivedViewDenial::RetainedBytesExceeded)
    }

    pub(super) fn into_input(self) -> BridgeScopedRecipeInput {
        self.input
    }
}

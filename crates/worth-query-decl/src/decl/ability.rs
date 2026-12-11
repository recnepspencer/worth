//! Domain abilities: the consumer-named [`Ability::Custom`] slots a program
//! grants, denies and requires like the built-in ones.

use std::collections::BTreeMap;

use worth_authz::{Ability, AbilityId, Rights};

use crate::names::check_name;
use crate::Error;

/// One set of domain abilities: a persisted namespace and each ability's
/// explicit slot and persisted name. Slots are persisted in every grant, so
/// they are explicit and never follow declaration order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AbilitySetDecl {
    namespace: &'static str,
    abilities: &'static [(AbilityId, &'static str)],
}

impl AbilitySetDecl {
    /// Refuses, in a constant, a slot used twice: two abilities sharing a
    /// slot would share every grant.
    pub const fn new(
        namespace: &'static str,
        abilities: &'static [(AbilityId, &'static str)],
    ) -> Self {
        let mut seen = 0u64;
        let mut unchecked = abilities;
        while let [(slot, _), rest @ ..] = unchecked {
            let bit = 1u64 << slot.get();
            assert!(seen & bit == 0, "two domain abilities share one slot");
            seen |= bit;
            unchecked = rest;
        }
        Self {
            namespace,
            abilities,
        }
    }

    pub const fn namespace(&self) -> &'static str {
        self.namespace
    }

    /// Every `(slot, name)` pair, in declaration order.
    pub const fn abilities(&self) -> &'static [(AbilityId, &'static str)] {
        self.abilities
    }

    /// Every ability of the set.
    pub fn rights(&self) -> Rights {
        self.abilities
            .iter()
            .fold(Rights::NONE, |rights, &(id, _)| {
                rights.with(Ability::Custom(id))
            })
    }
}

/// The slot an ability expression names, for a `const` context:
/// `Ability::Custom(custom_slot::<3>())`. It refuses, at compile time, a
/// slot outside [`AbilityId::CAPACITY`].
pub const fn custom_slot<const SLOT: u32>() -> AbilityId {
    AbilityId::slot::<SLOT>()
}

/// A fieldless enum of domain abilities; derive it with
/// `#[derive(WorthAbilities)]`, which also emits `const fn ability(self)`
/// and `From<Self> for Ability`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a set of domain abilities",
    note = "declare it with #[derive(WorthAbilities)] #[worth(abilities = \"acme.abilities\")] and an explicit `#[repr(u8)]` slot per variant"
)]
// v2-guard: law-trait
pub trait WorthAbilities: Copy + Eq + 'static {
    const ABILITIES: AbilitySetDecl;
    /// Every ability, in declaration order.
    const ALL: &'static [Self];

    fn slot(self) -> AbilityId;

    fn from_slot(slot: AbilityId) -> Option<Self>;

    /// The ability `ability` names, when it is one of this set.
    fn from_ability(ability: Ability) -> Option<Self> {
        match ability {
            Ability::Custom(slot) => Self::from_slot(slot),
            Ability::Read
            | Ability::ReadSensitive
            | Ability::Reveal
            | Ability::Write
            | Ability::Merge
            | Ability::Approve
            | Ability::Enter
            | Ability::Commit
            | Ability::Fork
            | Ability::Protect
            | Ability::BreakGlass
            | Ability::Delete => None,
        }
    }

    /// The rights holding exactly `abilities`.
    fn rights(abilities: &[Self]) -> Rights {
        abilities.iter().fold(Rights::NONE, |rights, ability| {
            rights.with(Ability::Custom(ability.slot()))
        })
    }
}

/// Checks a program's ability sets together: valid distinct namespaces,
/// valid distinct names within a set, and no slot claimed by two sets.
/// Returns the declared domain abilities.
pub(crate) fn check_ability_sets(sets: &[AbilitySetDecl]) -> Result<Rights, Error> {
    let mut slots: BTreeMap<u32, &'static str> = BTreeMap::new();
    let mut namespaces = BTreeMap::new();
    for set in sets {
        check_name(set.namespace)?;
        if namespaces.insert(set.namespace, ()).is_some() {
            return Err(Error::DuplicateName {
                name: set.namespace.to_owned(),
            });
        }
        let mut names = BTreeMap::new();
        for &(slot, name) in set.abilities {
            check_name(name)?;
            if names.insert(name, ()).is_some() {
                return Err(Error::invalid(
                    set.namespace,
                    format!("the ability `{name}` is declared twice"),
                ));
            }
            if let Some(first) = slots.insert(slot.get(), set.namespace) {
                return Err(Error::invalid(
                    set.namespace,
                    format!(
                        "domain ability slot {} is also claimed by `{first}`; every ability of a program has its own slot",
                        slot.get()
                    ),
                ));
            }
        }
    }
    Ok(sets
        .iter()
        .fold(Rights::NONE, |rights, set| rights.union(set.rights())))
}

//! Domain abilities: the consumer-named [`Ability::Custom`] abilities a
//! program grants, denies and requires like the built-in ones. Each is
//! identified by its namespace and persisted name alone
//! ([`AbilityId::named`]), so declaration order, new abilities and other
//! sets never move a persisted grant.

use worth_authz::{Ability, AbilityId, Rights};

use crate::names::check_name;
use crate::Error;

/// One set of domain abilities: a persisted namespace and each ability's
/// persisted name. An ability's identity is [`AbilityId::named`] of the two,
/// so the set carries no numbers to pick or keep stable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AbilitySetDecl {
    namespace: &'static str,
    names: &'static [&'static str],
}

impl AbilitySetDecl {
    /// Refuses, in a constant, a name used twice (two abilities sharing a
    /// name would share every grant) and more abilities than a program may
    /// hold ([`Rights::DOMAIN_CAPACITY`]).
    pub const fn new(namespace: &'static str, names: &'static [&'static str]) -> Self {
        assert!(
            names.len() <= Rights::DOMAIN_CAPACITY,
            "an ability set declares at most 256 abilities"
        );
        let mut unchecked = names;
        while let [name, rest @ ..] = unchecked {
            let mut later = rest;
            while let [other, after @ ..] = later {
                assert!(
                    !same(name, other),
                    "an ability set names one ability twice; every ability has its own name"
                );
                later = after;
            }
            unchecked = rest;
        }
        Self { namespace, names }
    }

    /// Refuses, in a constant, ability sets that cannot share one program:
    /// a namespace declared twice, two abilities sharing one identity, or
    /// more abilities in all than a program may hold. `worth_program!` runs
    /// it over the sets it lists.
    pub const fn check_program(sets: &[Self]) {
        let clash = clash(sets);
        assert!(
            !matches!(clash, Some(Clash::Namespace(_))),
            "two ability sets of this program share a namespace; every set has its own namespace"
        );
        assert!(
            !matches!(clash, Some(Clash::Identity(..))),
            "two abilities of this program share an identity digest; rename one of them"
        );
        assert!(
            !matches!(clash, Some(Clash::Capacity(_))),
            "this program declares more than 256 domain abilities"
        );
    }

    pub const fn namespace(&self) -> &'static str {
        self.namespace
    }

    /// Every ability's persisted name, in declaration order.
    pub const fn names(&self) -> &'static [&'static str] {
        self.names
    }

    /// The identity of the ability this set names `name`.
    pub const fn id(&self, name: &str) -> AbilityId {
        AbilityId::named(self.namespace, name)
    }

    /// Every `(identity, name)` pair, in declaration order.
    pub fn abilities(&self) -> impl Iterator<Item = (AbilityId, &'static str)> + '_ {
        self.names.iter().map(|&name| (self.id(name), name))
    }

    /// Every ability of the set.
    pub const fn rights(&self) -> Rights {
        let mut rights = Rights::NONE;
        let mut names = self.names;
        while let [name, rest @ ..] = names {
            rights = rights.with(Ability::Custom(self.id(name)));
            names = rest;
        }
        rights
    }
}

/// A fieldless enum of domain abilities; derive it with
/// `#[derive(WorthAbilities)]`, which also emits `const fn ability(self)`,
/// `const fn id(self)` and `From<Self> for Ability`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a set of domain abilities",
    note = "declare it with #[derive(WorthAbilities)] #[worth(abilities = \"acme.abilities\")] on a fieldless enum; each variant's identity is its namespace and name"
)]
// v2-guard: law-trait
pub trait WorthAbilities: Copy + Eq + 'static {
    const ABILITIES: AbilitySetDecl;
    /// Every ability, in declaration order.
    const ALL: &'static [Self];

    /// This ability's identity: its namespace and persisted name.
    fn id(self) -> AbilityId;

    /// The ability of this set whose identity is `id`.
    fn from_id(id: AbilityId) -> Option<Self> {
        Self::ALL.iter().copied().find(|ability| ability.id() == id)
    }

    /// The ability `ability` names, when it is one of this set.
    fn from_ability(ability: Ability) -> Option<Self> {
        match ability {
            Ability::Custom(id) => Self::from_id(id),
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
            rights.with(Ability::Custom(ability.id()))
        })
    }
}

/// Checks a program's ability sets together: valid names, distinct
/// namespaces, one identity per ability and at most
/// [`Rights::DOMAIN_CAPACITY`] abilities. Returns the declared domain
/// abilities.
pub(crate) fn check_ability_sets(sets: &[AbilitySetDecl]) -> Result<Rights, Error> {
    for set in sets {
        check_name(set.namespace)?;
        set.names.iter().try_for_each(|name| check_name(name))?;
    }
    match clash(sets) {
        None => Ok(sets
            .iter()
            .fold(Rights::NONE, |rights, set| rights.union(set.rights()))),
        Some(Clash::Namespace(namespace)) => Err(Error::DuplicateName {
            name: namespace.to_owned(),
        }),
        Some(Clash::Identity(first, second)) => Err(Error::invalid(
            second.0,
            format!(
                "the abilities `{}.{}` and `{}.{}` share one identity digest; rename one of them",
                first.0, first.1, second.0, second.1
            ),
        )),
        Some(Clash::Capacity(declared)) => Err(Error::invalid(
            sets.first().map_or("abilities", |set| set.namespace),
            format!(
                "{declared} domain abilities declared; a program holds at most {}",
                Rights::DOMAIN_CAPACITY
            ),
        )),
    }
}

/// Why ability sets cannot share one program.
#[derive(Clone, Copy, Debug)]
enum Clash {
    /// A namespace declared by two sets.
    Namespace(&'static str),
    /// Two `(namespace, name)` abilities sharing one identity digest.
    Identity((&'static str, &'static str), (&'static str, &'static str)),
    /// More abilities in all than a program holds.
    Capacity(usize),
}

/// The first reason `sets` cannot share one program, if any.
const fn clash(sets: &[AbilitySetDecl]) -> Option<Clash> {
    let mut declared = 0;
    let mut unchecked = sets;
    while let [set, rest @ ..] = unchecked {
        declared += set.names.len();
        let mut later = rest;
        while let [other, after @ ..] = later {
            if same(set.namespace, other.namespace) {
                return Some(Clash::Namespace(set.namespace));
            }
            later = after;
        }
        unchecked = rest;
    }
    if declared > Rights::DOMAIN_CAPACITY {
        return Some(Clash::Capacity(declared));
    }
    let mut held = Rights::NONE;
    let mut unchecked = sets;
    while let [set, rest @ ..] = unchecked {
        let mut names = set.names;
        while let [name, after @ ..] = names {
            let id = set.id(name);
            if held.contains(Ability::Custom(id)) {
                return Some(Clash::Identity(
                    first_holder(sets, id),
                    (set.namespace, name),
                ));
            }
            held = held.with(Ability::Custom(id));
            names = after;
        }
        unchecked = rest;
    }
    None
}

/// The first declared `(namespace, name)` whose identity is `id`.
const fn first_holder(sets: &[AbilitySetDecl], id: AbilityId) -> (&'static str, &'static str) {
    let mut unchecked = sets;
    while let [set, rest @ ..] = unchecked {
        let mut names = set.names;
        while let [name, after @ ..] = names {
            if set.id(name).get() == id.get() {
                return (set.namespace, name);
            }
            names = after;
        }
        unchecked = rest;
    }
    ("", "")
}

/// Whether two names are the same, in a constant.
const fn same(left: &str, right: &str) -> bool {
    let (mut left, mut right) = (left.as_bytes(), right.as_bytes());
    if left.len() != right.len() {
        return false;
    }
    while let ([a, left_rest @ ..], [b, right_rest @ ..]) = (left, right) {
        if *a != *b {
            return false;
        }
        (left, right) = (left_rest, right_rest);
    }
    true
}

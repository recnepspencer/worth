//! The two-principal S8 scenario and its twins: worlds that differ only in
//! what one principal may not observe, as the scenario declares it (not as
//! the engine under test decides it).

use std::collections::BTreeMap;

use worth_authz::{Ability, FieldPolicy, GrantTarget, RowRef, RowShape};
use worth_id::ScopeKey;
use worth_value::{SecretEnvelope, Value};

use super::disclosure_projection::sealed;
use super::world::{principal, row, FactWorld, Seed};

pub const VOCABULARY: [&str; 6] = ["alpha", "beta", "gamma", "delta", "omega", "sigma"];
pub const TITLE: usize = 0;
pub const AMOUNT: usize = 1;
pub const NOTE: usize = 2;

pub type Rows = BTreeMap<RowRef, Vec<Value>>;

pub fn shape() -> RowShape {
    RowShape::new([
        FieldPolicy::Open,
        FieldPolicy::Open,
        FieldPolicy::Sensitive,
        FieldPolicy::Secret,
    ])
}

pub fn alice() -> worth_id::EntityId {
    principal(1)
}

pub fn bob() -> worth_id::EntityId {
    principal(2)
}

/// Who sees what, by construction:
/// - scope 1: alice reads through her group, except row 11, which the group
///   is denied; nobody reads its notes.
/// - scope 2: bob alone reads it, notes included.
/// - scope 3: bob reads it all; alice reads only its even rows.
/// - scope 4: alice reads it all through her group, with no row rule.
pub fn facts() -> FactWorld {
    let mut world = FactWorld::new();
    let analysts = principal(10);
    world.join(alice(), analysts);
    world.allow(analysts, &[Ability::Read], scope(1));
    world.deny(
        analysts,
        &[Ability::Read],
        GrantTarget::Entity(row(1, 11).entity()),
    );
    world.allow(bob(), &[Ability::Read, Ability::ReadSensitive], scope(2));
    world.allow(bob(), &[Ability::Read], scope(3));
    for slot in (0..12).step_by(2) {
        world.allow(
            alice(),
            &[Ability::Read],
            GrantTarget::Entity(row(3, slot).entity()),
        );
    }
    world.allow(analysts, &[Ability::Read], scope(4));
    world
}

fn scope(scope: u64) -> GrantTarget {
    GrantTarget::Scope(ScopeKey::__from_raw_storage(scope))
}

/// The scenario's declaration of what `who` sees: `None` for a hidden row,
/// otherwise the fields it withholds.
pub fn declared_view(who: worth_id::EntityId, at: RowRef) -> Option<Vec<usize>> {
    let (scope, slot) = (at.scope().get(), at.entity().slot());
    let sees = if who == alice() {
        match scope {
            1 => slot != 11,
            3 => slot % 2 == 0,
            4 => true,
            _ => false,
        }
    } else {
        matches!(scope, 2 | 3)
    };
    let reads_notes = who == bob() && scope == 2;
    sees.then(|| if reads_notes { vec![] } else { vec![NOTE] })
}

pub fn title(seed: &mut Seed) -> String {
    let words = 1 + seed.below(5);
    (0..words)
        .map(|_| VOCABULARY[seed.below(VOCABULARY.len() as u64) as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

fn random_row(seed: &mut Seed, secret: SecretEnvelope) -> Vec<Value> {
    vec![
        Value::text(title(seed)),
        Value::Int(seed.below(40) as i64),
        Value::text(title(seed)),
        Value::secret(secret),
    ]
}

/// Twelve rows in each of four scopes.
pub fn base_rows(seed: &mut Seed) -> Rows {
    let secret = sealed(1);
    let mut rows = Rows::new();
    for scope in 1..=4 {
        for slot in 0..12 {
            rows.insert(row(scope, slot), random_row(seed, secret.clone()));
        }
    }
    rows
}

/// A twin of `rows` for `who`: every hidden row rewritten or dropped, new
/// hidden rows added, and every withheld field rewritten. What `who` may
/// observe is untouched.
pub fn twin_for(who: worth_id::EntityId, rows: &Rows, seed: &mut Seed) -> Rows {
    let other_secret = sealed(2);
    let mut twin = Rows::new();
    for (&at, values) in rows {
        match declared_view(who, at) {
            None if seed.below(4) == 0 => {}
            None => {
                twin.insert(at, random_row(seed, other_secret.clone()));
            }
            Some(withheld) => {
                let mut values = values.clone();
                for field in withheld {
                    values[field] = Value::text(title(seed));
                }
                twin.insert(at, values);
            }
        }
    }
    for extra in 0..1 + seed.below(6) {
        let at = if who == alice() {
            row(2, 100 + extra)
        } else {
            row(1, 100 + extra)
        };
        twin.insert(at, random_row(seed, other_secret.clone()));
    }
    twin
}

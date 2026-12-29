use worth_query_decl::{
    ChangedKey, RuleChanges, RuleDecl, Scope, ScopeRows, Violation, Watch, WorthInvariant,
    WorthRule, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "yard.crate")]
pub struct Crate {
    pub load: u32,
}

/// Charges for each edit it weighs.
pub struct Weighed;

impl WorthRule for Weighed {
    const RULE: RuleDecl =
        RuleDecl::changes("yard.weighed", &[Watch::rows::<Crate>()], &[], weigh);
}

fn weigh(changes: &RuleChanges<'_>) -> Result<(), Violation> {
    changes.charge(0)?;
    for _ in changes.changed::<Crate>()? {
        changes.charge(1)?;
    }
    Ok(())
}

/// Charges for each row of its scope, which carries no lookups.
pub struct Bounded;

impl WorthInvariant for Bounded {
    const NAME: &'static str = "yard.bounded";
    type Entity = Crate;

    fn prepare_scope(changed: ChangedKey<'_, Crate>) -> Scope<Crate> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Crate>, rows: ScopeRows<'_, Crate>) -> Result<(), Violation> {
        for row in rows.iter() {
            rows.charge(1)?;
            row.get(Crate::LOAD)?;
        }
        Ok(())
    }
}

fn main() {
    assert_eq!(Weighed::RULE.name(), "yard.weighed");
}

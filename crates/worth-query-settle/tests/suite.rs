//! Each installed program owns a single, scoped read fence.
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthEntity};
use worth_query_settle::{SettleError, SettlementBindings};

#[derive(WorthEntity)]
#[worth(name = "inventory.part")]
pub struct Part {
    pub quantity: i64,
}

worth_program! {
    pub struct Inventory;
    name: "inventory",


    declare: [Part],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_caught_read_poisons_only_the_active_installation() -> Result<(), SettleError> {
    let install = || {
        SettlementBindings::default().finish_governed::<Inventory, SettleError>(None, |_| Ok(()))
    };
    let (_, first) = install()?;
    let (_, other) = install()?;
    let result = first.confinement().confine(std::convert::identity, || {
        assert!(other.confinement().check().is_ok());
        assert!(matches!(
            first.confinement().check(),
            Err(SettleError::UnconfinedRead)
        ));
        Ok(())
    });
    assert!(matches!(result, Err(SettleError::UnconfinedRead)));
    first.confinement().check()
}

#[test]
fn followed_answers_keep_candidates_and_distinguish_retired_from_withheld(
) -> Result<(), worth_value::Error> {
    use worth_query_settle::Followed;
    use worth_value::{decode_admitted, encode_column, DecodeBudget};
    for answer in [
        Followed::Live(9_u64),
        Followed::Broken {
            candidates: vec![7, 9],
        },
        Followed::Retired,
        Followed::Withheld,
    ] {
        assert_eq!(encode_column(&answer)?.decode()?, answer);
    }
    let mut invalid = encode_column(&Followed::<u64>::Withheld)?.into_vec();
    assert_eq!(invalid.pop(), Some(3));
    invalid.push(4);
    assert!(matches!(
        decode_admitted::<Followed<u64>>(&invalid, DecodeBudget::STORED),
        Err(worth_value::Error::UnknownTag { tag: 4 })
    ));
    Ok(())
}

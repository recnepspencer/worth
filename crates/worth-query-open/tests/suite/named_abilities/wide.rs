//! Seventy abilities of one namespace, past the 64 a single word holds:
//! each is granted, denied, disclosed and revoked by its own identity,
//! and a reopen keeps every one.

use worth_query_decl::lowering::{Disclosed, WorthAbilities};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, EntityRef, RebacPolicy, Rights,
    WorthAbilities, WorthAction, WorthEntity,
};
use worth_query_host::{Acted, Grant, GrantTarget, Home, Run, SnapshotRead};
use worth_query_open::RamDisk;

use super::super::fixture::{principal, EDITOR, SCOPE};
use super::{holder, open};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "wide.abilities")]
pub enum Wide {
    A00,
    A01,
    A02,
    A03,
    A04,
    A05,
    A06,
    A07,
    A08,
    A09,
    A10,
    A11,
    A12,
    A13,
    A14,
    A15,
    A16,
    A17,
    A18,
    A19,
    A20,
    A21,
    A22,
    A23,
    A24,
    A25,
    A26,
    A27,
    A28,
    A29,
    A30,
    A31,
    A32,
    A33,
    A34,
    A35,
    A36,
    A37,
    A38,
    A39,
    A40,
    A41,
    A42,
    A43,
    A44,
    A45,
    A46,
    A47,
    A48,
    A49,
    A50,
    A51,
    A52,
    A53,
    A54,
    A55,
    A56,
    A57,
    A58,
    A59,
    A60,
    A61,
    A62,
    A63,
    A64,
    A65,
    A66,
    A67,
    A68,
    A69,
}

#[derive(WorthEntity)]
#[worth(name = "wide.dossier")]
pub struct Dossier {
    #[worth(capability = Wide::A03)]
    pub low: i64,
    #[worth(capability = Wide::A69)]
    pub high: i64,
}

#[derive(WorthAction)]
#[worth(name = "wide.file", writes(Dossier))]
pub struct File {}

#[worth_query_host::action(name = "wide.insert_dossier", writes(Dossier))]
pub fn insert_dossier(
    d: &mut worth_query_host::Draft<'_, Archive, InsertDossier>,
    scope: Option<u64>,
    low: i64,
    high: i64,
) -> Result<worth_query_decl::EntityRef<Dossier>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Dossier { low, high }),
        None => d.insert(Dossier { low, high }),
    }
}

worth_program! {
    pub struct Archive;
    name: "wide",



    declare: [Dossier, Wide, File, InsertDossier],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn every() -> Vec<Ability> {
    Wide::ALL.iter().map(|ability| ability.ability()).collect()
}

/// Which of the seventy `who` may exercise on `target`, in declaration order.
fn held(home: &Home<Archive>, who: EntityId, target: GrantTarget) -> Vec<bool> {
    let session = home.session(who).unwrap();
    every()
        .into_iter()
        .map(|ability| session.can(ability, target).unwrap())
        .collect()
}

/// The dossier's low and high fields as `who` observes them.
fn seen(home: &Home<Archive>, who: EntityId, row: EntityRef<Dossier>) -> [Disclosed<i64>; 2] {
    let view = home.session(who).unwrap().pin().unwrap().view(row).unwrap();
    [view.low, view.high]
}

#[test]
fn seventy_named_abilities_grant_deny_disclose_revoke_and_reopen() {
    let disk = RamDisk::new();
    let home = open::<Archive>(&disk);
    let keeper = principal(&home, "keeper", EDITOR);
    let clerk = holder(&home, "clerk", &every());
    let upper = holder(&home, "upper", every().get(64..).unwrap());
    let (row, _) = home
        .session(keeper)
        .unwrap()
        .act(Run::fresh(InsertDossier {
            scope: None,
            low: 1,
            high: 2,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let scope = GrantTarget::Scope(SCOPE);
    let on_row = GrantTarget::Entity(row.id());
    let above_64: Vec<bool> = (0..Wide::ALL.len()).map(|i| i >= 64).collect();
    assert_eq!(Wide::ALL.len(), 70);
    assert!(held(&home, clerk, scope).into_iter().all(|held| held));
    assert_eq!(held(&home, upper, scope), above_64);
    let (low, high) = (Disclosed::Present(1), Disclosed::Present(2));
    assert_eq!(seen(&home, clerk, row), [low, high]);
    assert_eq!(seen(&home, upper, row), [Disclosed::Withheld, high]);

    // A deny of the seventieth on the row withholds its field alone.
    let denial = worth_query_host::grant_named(b"clerk-not-high");
    let deny = Grant::deny(
        denial,
        clerk,
        Rights::NONE.with(Wide::A69.ability()),
        on_row,
    );
    home.govern(|tx| tx.grant(&deny)).unwrap();
    let mut denied = vec![true; Wide::ALL.len()];
    denied.pop();
    denied.push(false);
    let check_denied = |home: &Home<Archive>| {
        assert_eq!(held(home, clerk, on_row), denied);
        assert_eq!(seen(home, clerk, row), [low, Disclosed::Withheld]);
        assert_eq!(held(home, upper, on_row), above_64);
    };
    check_denied(&home);
    drop(home);
    disk.crash();
    let home = open::<Archive>(&disk);
    check_denied(&home);

    // Revoking the deny discloses it again; revoking the allow holds none.
    home.govern(|tx| tx.revoke(on_row, denial)).unwrap();
    assert_eq!(seen(&home, clerk, row), [low, high]);
    let allowed = worth_query_host::grant_named(b"clerk");
    home.govern(|tx| tx.revoke(scope, allowed)).unwrap();
    let none = vec![false; Wide::ALL.len()];
    assert_eq!(held(&home, clerk, scope), none);
    drop(home);
    disk.crash();
    let home = open::<Archive>(&disk);
    assert_eq!(held(&home, clerk, scope), none);
    assert_eq!(held(&home, upper, scope), above_64);
    assert_eq!(seen(&home, upper, row), [Disclosed::Withheld, high]);
}

//! Pending votes on a protected application branch during SCIM changes.
use super::{
    enterprise_world::{Enterprise, OKTA},
    fixture::Test,
    passkey_device::ORIGIN,
    scim::{hex, patch, user},
};
use std::{num::NonZeroU8, sync::Arc};
use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchPolicyDecl, WorthBranchPolicy,
};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy, Rights,
    ScopeKey, WorthBranch, WorthEntity,
};
use worth_query_host::{
    ApprovalDiscard, Draft, Grant, GrantTarget, Home, HomeId, PrincipalStatus, Run, Session, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_sso::{FederatedSubject, RelyingParty};

#[derive(WorthEntity)]
#[worth(name = "review.part")]
pub struct Part {
    pub size: u32,
}

#[worth_query_host::action(name = "review.edit", writes(Part))]
pub fn edit(
    d: &mut Draft<'_, App, Edit>,
    size: u32,
) -> Result<EntityRef<Part>, worth_query_host::Error> {
    d.insert(Part { size })
}

const TEAMS: QuorumExpr = QuorumExpr::BranchGroups {
    distinct_signers: true,
    distinct_from_authors: true,
};

#[worth_query_host::action(name = "review.release", writes(Part), branch_quorum = TEAMS)]
pub fn release(
    d: &mut Draft<'_, App, Release>,
    size: u32,
) -> Result<EntityRef<Part>, worth_query_host::Error> {
    d.insert(Part { size })
}

pub struct Review;
impl ::worth_query_decl::__macro::WorthDeclaration for Review {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Review {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "review.policy",
        &[],
        &[ApprovalRule::new(
            "review.teams",
            ApprovalTrigger::Always,
            TEAMS,
        )],
    );
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Review, forbid_direct_writes)]
pub struct Main;

worth_program! {
    pub struct App;
    name: "review",

    declare: [Review, Main, Part, Edit, Release],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) fn signer(home: &Home<App>, key: &[u8]) -> Test<Session<App>> {
    let who = home.govern(|tx| tx.set_principal(key, true))?.0;
    for (tag, target) in [
        (0, GrantTarget::Branch(MAIN)),
        (1, GrantTarget::Scope(ScopeKey::DEFAULT)),
    ] {
        let label = [key, &[tag]].concat();
        let rights = Rights::of(&[
            Ability::Enter,
            Ability::Fork,
            Ability::Commit,
            Ability::Read,
            Ability::Write,
            Ability::ReadSensitive,
            Ability::Approve,
            Ability::Merge,
        ]);
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(&label),
                who,
                rights,
                target,
            ))
        })?;
    }
    Ok(home.session(who)?)
}

#[test]
fn scim_rejudges_a_pending_team_vote_and_never_lifts_a_local_suspension() -> Test {
    let w = Enterprise::open()?;
    let idp = Arc::new(w.sso.identity().clone());
    let auth = idp.step_up_authenticator(RelyingParty::new(ORIGIN)?, true);
    let config = HomeConfig::new(
        HomeId::from_bytes([6; 16]),
        w.clock.clone(),
        CursorKey::new([17; 32]),
    );
    let (app, _) =
        worth_query_open::HomeBuilder::<App>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    auth.bind(&app)?;
    assert!(auth.clone().bind(&w.bank).is_err());
    let token = w.scim_token(OKTA, 1)?;
    let alice = FederatedSubject::from_principal_key(b"idp:okta:sub:alice").ok_or("subject")?;
    let path = format!("/scim/v2/Users/{}", hex("alice"));
    let active = |value| -> Test {
        let op = format!(r#"{{"op":"replace","path":"active","value":{value}}}"#);
        assert_eq!(w.scim("PATCH", &path, &token, &patch(&[&op]))?.status, 200);
        Ok(())
    };
    assert_eq!(
        w.scim(
            "POST",
            "/scim/v2/Users",
            &token,
            &user("alice", "alice@example.com", true)
        )?
        .status,
        201
    );
    let lander = signer(&app, b"lander")?;
    let local = signer(&app, b"local")?;
    let reviewer = signer(&app, &alice.principal_key())?;
    let other = signer(&app, b"idp:okta:sub:other")?;
    let g = worth_query_ops::OpsHome::new(&app).governance();
    let quality = app.govern(|tx| tx.set_principal(b"quality", true))?.0;
    let structural = app.govern(|tx| tx.set_principal(b"structural", true))?.0;
    let one = NonZeroU8::MIN;
    let who = reviewer.principal();
    app.govern(|tx| tx.set_member(who, quality, true))?;
    app.govern(|tx| tx.set_member(who, structural, true))?;
    app.govern(|tx| tx.set_member(other.principal(), quality, true))?;
    let source = local.branches().create("proposal")?;
    local.branches().switch(source)?;
    for size in [5, 6] {
        local.act(Run::fresh(Edit { size }))?.executed()?;
    }
    let plan = lander
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))?;
    let progress = || -> Test<_> {
        use worth_query_ops::OpsReadinessExt;
        Ok(lander
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source))?
            .readiness()?
            .details()
            .approvals
            .first()
            .ok_or("one rule")?
            .1
            .clone())
    };
    let discard = || -> Test<_> {
        Ok(progress()?
            .discarded
            .into_iter()
            .next()
            .ok_or("a discard")?
            .1)
    };
    reviewer.branches().approve(plan.proposal()?)?;
    assert!(!progress()?.met());
    app.govern(|tx| tx.set_approval_group(MAIN, quality, Some(one)))?;
    app.govern(|tx| tx.set_approval_group(MAIN, structural, Some(one)))?;
    assert!(app.govern_read(|tx| tx.approval_groups(source))?.is_empty());
    assert!(!progress()?.met());
    other.branches().approve(plan.proposal()?)?;
    assert!(progress()?.met());
    app.govern(|tx| tx.set_member(other.principal(), quality, false))?;
    assert_eq!(discard()?, ApprovalDiscard::LacksAbility);
    app.govern(|tx| tx.set_member(other.principal(), quality, true))?;
    active(false)?;
    assert_eq!(g.principal_status(who)?, PrincipalStatus::Suspended);
    assert_eq!(discard()?, ApprovalDiscard::Inactive);
    assert!(lander.branches().merge_branch(source, None, None).is_err());
    active(true)?;
    assert!(progress()?.met());
    idp.link_federated_author(&app, local.principal(), &alice)?;
    assert_eq!(discard()?, ApprovalDiscard::AuthorCannotApprove);
    assert!(!progress()?.met());
    app.govern(|tx| tx.set_approval_group(MAIN, structural, None))?;
    assert!(progress()?.met());
    active(false)?;
    g.deactivate_principal(who)?;
    active(true)?;
    assert_eq!(g.principal_status(who)?, PrincipalStatus::Suspended);
    app.govern(|tx| tx.set_principal(&alice.principal_key(), true))?;
    assert_eq!(w.scim("DELETE", &path, &token, "")?.status, 204);
    assert_eq!(g.principal_status(who)?, PrincipalStatus::Suspended);
    assert_eq!(discard()?, ApprovalDiscard::Inactive);
    lander.branches().merge_branch(source, None, None)?;
    Ok(())
}

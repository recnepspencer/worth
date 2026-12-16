//! The ERP sync plugin certified on the desk itself: the reference
//! provider keeps the effect contract, and the plugin, installed from its
//! signed manifest and landing work only through the fenced doors, passes
//! all twelve checks. A zombie variant that writes a superseded attempt's
//! result through its own session fails the zombie check alone, so the
//! checks bite on this desk too.
use worth_devtools::{
    check_admission_plugin, AdmissionCheck, AdmissionFault, AdmissionPluginBench, AdmissionReport,
    Error as Unchecked, SandboxProvider,
};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthAction, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, EffectIntent, EffectPayload, Grant, GrantTarget, Home, HomeConfig, InlineBytes,
    RamMedia, Rights, Run, MAIN,
};

use super::certification_world::{Behaviour, Certified};

#[derive(WorthSchema)]
#[worth(entity = "relay.parcel")]
pub struct Parcel {
    pub label: BoundedString<16>,
}

#[derive(WorthAction)]
#[worth(action = "relay.ship", writes(Parcel), effect = external)]
pub struct Ship {}

worth_program! {
    pub struct Relay;
    name: "relay",
    version: 1,
    entities: [Parcel],
    actions: [Ship],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

struct Bench {
    behaviour: Behaviour,
    provider: SandboxProvider,
}

impl AdmissionPluginBench for Bench {
    type Provider = SandboxProvider;
    type Program = Relay;
    type World = Certified;

    fn provider(&self) -> &SandboxProvider {
        &self.provider
    }

    fn open(
        &self,
        media: RamMedia,
        config: HomeConfig,
    ) -> Result<Home<Relay>, worth_query_host::Error> {
        Ok(Home::<Relay>::open(media, config)?.0)
    }

    fn send(&self, home: &Home<Relay>, number: u64) -> Result<(), worth_query_host::Error> {
        let g = home.governance();
        let clerk = g.register_principal(b"clerk")?;
        let rights = Rights::of(&[Ability::Enter, Ability::Commit]);
        g.grant(&Grant::allow(
            g.grant_id(b"clerk@main"),
            clerk,
            rights,
            GrantTarget::Branch(MAIN),
        ))?;
        let shipped = home
            .session(clerk)?
            .act::<Ship, _>(Run::Fresh, clerk, None, |draft| {
                let payload = EffectPayload::Inline(InlineBytes::try_new(b"parcel".to_vec())?);
                draft.send_effect(EffectIntent {
                    destination: 1,
                    operation: number,
                    payload,
                })?;
                Ok(())
            });
        shipped.and_then(Acted::executed).map(|_| ())
    }

    fn world(&self, secret: u64) -> Result<Certified, Unchecked> {
        Certified::open(self.behaviour, 1 + 40 * secret)
    }
}

fn certify(behaviour: Behaviour) -> Result<AdmissionReport, Unchecked> {
    let bench = Bench {
        behaviour,
        provider: SandboxProvider::new(),
    };
    check_admission_plugin(&bench, 1)
}

#[test]
fn the_erp_sync_plugin_passes_all_twelve_checks() -> Result<(), Unchecked> {
    let report = certify(Behaviour::Honest)?;
    assert!(report.conforms(), "{report:?}");
    assert_eq!(report.passed(), 12);
    Ok(())
}

#[test]
fn a_zombie_sync_plugin_fails_the_zombie_check_alone() -> Result<(), Unchecked> {
    let report = certify(Behaviour::Zombie)?;
    let found: Vec<_> = report.findings.iter().map(|f| (f.check, f.fault)).collect();
    let zombie = (
        AdmissionCheck::ZombieLeaseRejected,
        AdmissionFault::StaleWriteLanded,
    );
    assert_eq!(found, [zombie], "{report:?}");
    assert_eq!(report.passed(), 11);
    Ok(())
}

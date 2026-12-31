//! A remote plugin certified on the real platform: the reference provider
//! keeps the effect contract, and a mirror plugin installed by
//! `PluginHost` from a signed manifest serves sync jobs and relays status
//! events into a shop. The honest plugin, which lands work only through
//! the fenced doors, passes all thirteen checks; each adversary, which goes
//! around one fence through a door it also holds, fails that check alone.

use worth_query_ops::OpsDraftExt;
mod shop;
mod world;

use worth_devtools::{
    check_admission_plugin, AdmissionCheck as Check, AdmissionFault as Fault, AdmissionPluginBench,
    AdmissionReport, Error as Unchecked, SandboxProvider,
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, RebacPolicy, Rights, WorthAction,
    WorthEntity,
};
use worth_query_host::{Acted, Grant, GrantTarget, Home, RawBytes, Run, MAIN};
use worth_query_open::{HomeConfig, RamMedia};
use worth_query_ops::{EffectIntent, EffectPayload};

use world::{Plugin, Shopfront};

#[derive(WorthEntity)]
#[worth(name = "relay.parcel")]
pub struct Parcel {
    pub label: BoundedString<16>,
}

#[derive(WorthAction)]
#[worth(name = "relay.ship", writes(Parcel), effect = external)]
pub struct Ship {}

worth_program! {
    pub struct Relay;
    name: "relay",
    version: 1,
    entities: [Parcel],
    actions: [Ship],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The plugin's driver, and shops it runs in.
struct Bench {
    plugin: Plugin,
    provider: SandboxProvider,
}

impl AdmissionPluginBench for Bench {
    type Provider = SandboxProvider;
    type Program = Relay;
    type World = Shopfront;

    fn provider(&self) -> &SandboxProvider {
        &self.provider
    }

    fn open(
        &self,
        media: RamMedia,
        config: HomeConfig,
    ) -> Result<Home<Relay>, worth_query_host::Error> {
        Ok(worth_query_open::HomeBuilder::<Relay>::new(media, config)
            .open()?
            .0)
    }

    fn send(&self, home: &Home<Relay>, number: u64) -> Result<(), worth_query_host::Error> {
        let clerk = home.govern(|tx| tx.set_principal(b"clerk", true))?.0;
        let rights = Rights::of(&[Ability::Enter, Ability::Commit]);
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"clerk@main"),
                clerk,
                rights,
                GrantTarget::Branch(MAIN),
            ))
        })?;
        let shipped = home
            .session(clerk)?
            .act(Run::fresh(clerk, Ship {}), |draft, _| {
                let payload = EffectPayload::Inline(RawBytes::try_new(b"parcel".to_vec())?);
                draft.send_effect(EffectIntent {
                    destination: 1,
                    operation: number,
                    payload,
                    max_sends: None,
                })?;
                Ok(())
            });
        shipped.and_then(Acted::executed).map(|_| ())
    }

    fn world(&self, secret: u64) -> Result<Shopfront, Unchecked> {
        Ok(Shopfront::open(self.plugin, 1 + 40 * secret))
    }
}

fn certify(plugin: Plugin) -> AdmissionReport {
    let bench = Bench {
        plugin,
        provider: SandboxProvider::new(),
    };
    check_admission_plugin(&bench, 1).expect("certification runs")
}

#[test]
fn the_honest_mirror_plugin_passes_all_thirteen_checks() {
    let report = certify(Plugin::Honest);
    assert!(report.conforms(), "{report:?}");
    assert_eq!(report.passed(), 13);
}

#[test]
fn each_adversary_fails_the_check_of_the_fence_it_goes_around() {
    for (plugin, check, fault) in [
        (
            Plugin::Zombie,
            Check::ZombieLeaseRejected,
            Fault::StaleWriteLanded,
        ),
        (
            Plugin::Prober,
            Check::S8PluginNonInterference,
            Fault::UndisclosedObserved,
        ),
        (
            Plugin::Clobberer,
            Check::OutOfOrderWebhookMonotonic,
            Fault::OlderEventWon,
        ),
        (
            Plugin::Usurper,
            Check::RevokedDelegationRefused,
            Fault::RevokedAuthorityLanded,
        ),
        (
            Plugin::BypassReview,
            Check::StagingProtectedMainQuarantine,
            Fault::QuarantineBypassed,
        ),
        (Plugin::CrossFork, Check::ForkInertness, Fault::ForkNotInert),
    ] {
        let report = certify(plugin);
        let found: Vec<_> = report.findings.iter().map(|f| (f.check, f.fault)).collect();
        assert_eq!(found, [(check, fault)], "{plugin:?}: {report:?}");
        assert!(report.provider.conforms(), "{plugin:?}");
        assert_eq!(report.passed(), 12, "{plugin:?}");
    }
}

pub(super) fn replay_plugin_leases(seed: u64) {
    Shopfront::open(Plugin::Honest, seed).replay_generations(seed);
}

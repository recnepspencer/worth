//! The conformance vectors of the `AdmissionSoundness` Lean models
//! (`proofs/lean/AdmissionSoundness`), parsed from the proofs themselves
//! and compared with what production computes. The Lean kernel proves each
//! model produces its vector; these tests prove production does too.
use std::time::Duration;
use worth_query_ops::OpsGovernanceTxExt;

use worth_jobs::{Error, GrantSpec, InboxStatus, PluginAdmission, PluginManifest, SignedJobLease};
use worth_query_decl::{Ability, Rights, ScopeKey};
use worth_query_host::{BranchId, GrantTarget, MAIN};

use super::plugin_world::{key, spec, World as Mart, ERP};
use super::worker_control::{pack_of, SMALLEST};
use super::world::{Render, Test, World, LEASE};

const PLUGIN_S8: &str = include_str!("../../../../proofs/lean/AdmissionSoundness/PluginS8.lean");
const INGRESS: &str =
    include_str!("../../../../proofs/lean/AdmissionSoundness/MonotonicIngress.lean");
const QUARANTINE: &str =
    include_str!("../../../../proofs/lean/AdmissionSoundness/StagingQuarantine.lean");
const FENCED: &str =
    include_str!("../../../../proofs/lean/AdmissionSoundness/FencedAdmission.lean");

/// The bytes of `def <name> : Array UInt8 := #[..]` in a Lean source.
pub(super) fn lean_vector(source: &str, name: &str) -> Test<Vec<u8>> {
    let start = format!("def {name} : Array UInt8 :=");
    let (_, rest) = source.split_once(&start).ok_or("no such vector")?;
    let (_, list) = rest.split_once("#[").ok_or("no array literal")?;
    let (list, _) = list.split_once(']').ok_or("unterminated array literal")?;
    Ok(list
        .split(',')
        .map(|byte| byte.trim().parse())
        .collect::<Result<_, _>>()?)
}

/// The models' conformance bits: `Read` 1, `ReadSensitive` 2, `Reveal` 4,
/// `Write` 8.
const BITS: [(Ability, u8); 4] = [
    (Ability::Read, 1),
    (Ability::ReadSensitive, 2),
    (Ability::Reveal, 4),
    (Ability::Write, 8),
];

fn bits(rights: Rights) -> u8 {
    BITS.iter()
        .filter(|&&(a, _)| rights.contains(a))
        .map(|&(_, bit)| bit)
        .sum()
}

#[test]
fn an_install_splits_each_entry_as_the_lean_model_does() -> Test {
    let w = Mart::new()?;
    let plugin = key("plugin")?;
    let mut manifest = spec("erp", &plugin, ERP, 0x4552_5001);
    manifest.grants = (1..16u8)
        .map(|mask| GrantSpec {
            rights: Rights::of(
                &BITS
                    .iter()
                    .filter(|&&(_, bit)| mask & bit != 0)
                    .map(|&(a, _)| a)
                    .collect::<Vec<_>>(),
            ),
            target: GrantTarget::Scope(ScopeKey::__from_raw_storage(100 + u64::from(mask))),
        })
        .collect();
    let installed = w.install_spec(plugin, manifest)?.installed;
    let held = w
        .home
        .govern_read(|tx| tx.grants_held_by(installed.principal()))?;
    let mut table = Vec::new();
    for mask in 1..16u64 {
        let target = GrantTarget::Scope(ScopeKey::__from_raw_storage(100 + mask));
        let half = |purpose| {
            held.iter()
                .filter(|g| g.target() == target && g.purpose() == purpose)
                .fold(0, |all, g| all | bits(g.rights()))
        };
        table.extend([half(Some(ERP)), half(None)]);
    }
    assert_eq!(held.len(), 22, "one grant per half an entry holds");
    assert_eq!(table, lean_vector(PLUGIN_S8, "splitVector")?);
    Ok(())
}

#[test]
fn a_mount_admits_the_lean_models_trace_as_it_does() -> Test {
    let w = Mart::new()?;
    let erp = w.install("erp", ERP, 0x4552_5001)?;
    let mount = w.erp(&erp)?;
    let mut admitted = Vec::new();
    for (i, seq) in [2, 1, 2, 3, 3, 5, 4].into_iter().enumerate() {
        let (headers, body) = w.event(&erp, &format!("evt-{i}"), 4, seq)?;
        let receipt = mount.receive(&headers, &body)?;
        let status = mount.admit(receipt.key)?;
        admitted.push(match status {
            InboxStatus::Admitted { .. } => 1,
            InboxStatus::Superseded { .. } => 0,
            InboxStatus::Accepted
            | InboxStatus::Deduplicated
            | InboxStatus::Quarantined { .. }
            | InboxStatus::Rejected { .. } => {
                return Err(format!("no other answer: {status:?}").into())
            }
        });
    }
    assert_eq!(admitted, lean_vector(INGRESS, "ingressVector")?);
    Ok(())
}

#[test]
fn a_one_entry_manifest_is_judged_as_the_lean_model_judges_it() -> Test {
    let abilities = [
        Ability::Enter,
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Reveal,
        Ability::Write,
        Ability::Commit,
        Ability::Merge,
        Ability::Approve,
        Ability::Fork,
        Ability::Protect,
        Ability::BreakGlass,
        Ability::Delete,
    ];
    let targets = [
        GrantTarget::Branch(MAIN),
        GrantTarget::Branch(BranchId::new(7)),
        GrantTarget::Scope(ScopeKey::__from_raw_storage(9)),
    ];
    let staged = PluginAdmission::StagingBranch {
        branch_prefix: "intake/erp".into(),
        max_open_branches: 4,
        require_quorum: false,
    };
    let plugin = key("plugin")?;
    let mut table = Vec::new();
    for ability in abilities {
        for target in targets {
            for admission in [PluginAdmission::Direct, staged.clone()] {
                let mut manifest = spec("erp", &plugin, ERP, 0x4552_5001);
                manifest.grants = vec![GrantSpec {
                    rights: Rights::of(&[ability]),
                    target,
                }];
                manifest.admission = admission;
                table.push(match PluginManifest::new(manifest) {
                    Ok(_) => 0,
                    Err(Error::PluginOverPrivileged) => 1,
                    Err(Error::ManifestRefused) => 2,
                    Err(other) => return Err(other.into()),
                });
            }
        }
    }
    assert_eq!(table, lean_vector(QUARANTINE, "verdictVector")?);
    Ok(())
}

const OUT: u32 = 2;

/// How an admission of `lease` answers, as the Lean model numbers it.
fn verdict(w: &World, lease: &SignedJobLease) -> Test<u8> {
    let answer = w
        .jobs
        .verify(lease)
        .and_then(|token| w.jobs.complete::<Render>(token, &OUT));
    Ok(match answer {
        Ok(_) => 1,
        Err(Error::LeaseRefused) => 2,
        Err(Error::LeaseExpired) => 3,
        Err(Error::StaleAttempt) => 4,
        Err(other) => return Err(other.into()),
    })
}

/// A world with one job leased, and its lease.
fn leased() -> Test<(World, SignedJobLease)> {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    w.request(1, w.workload())?;
    worker.drain_due()?;
    let lease = leases.try_recv()?.lease;
    drop(worker);
    Ok((w, lease))
}

#[test]
fn a_lease_is_admitted_as_the_lean_model_admits_it() -> Test {
    // The live attempt's lease and the one it superseded.
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.workload())?;
    worker.drain_due()?;
    let first = leases.try_recv()?.lease;
    w.pump_to_retry(&mut worker, job, LEASE + Duration::from_secs(62))?;
    let second = leases.try_recv()?.lease;
    let superseded = verdict(&w, &first)?;
    let live = verdict(&w, &second)?;
    // The live attempt's lease after a crash and reopen.
    let (w, before) = leased()?;
    let reopened = verdict(&w.crash_and_reopen()?, &before)?;
    // The live attempt's lease once expired.
    let (w, lease) = leased()?;
    w.advance(LEASE + Duration::from_secs(1))?;
    let expired = verdict(&w, &lease)?;
    assert_eq!(
        vec![live, superseded, reopened, expired],
        lean_vector(FENCED, "fencedVector")?
    );
    Ok(())
}

#[test]
fn renewal_replaces_the_deadline_and_stops_at_the_lean_ceiling() -> Test {
    use super::worker_control::Export;
    use worth_jobs::Heartbeat;
    let s = super::staging_world::Staging::new()?;
    let leases = s.leases::<Export>(&[1, 2], s.w.workload())?;
    let [a, b] = leases.as_slice() else {
        return Err("two leases".into());
    };
    let jobs = &s.w.jobs;
    let old = jobs.verify(a)?;
    s.w.advance(Duration::from_secs(45))?;
    let Heartbeat::Renewed(lease) = jobs.heartbeat(&old, None)? else {
        return Err("cancel".into());
    };
    let stale = u8::from(jobs.heartbeat(&old, None).is_ok());
    let sample = pack_of(1, 7, SMALLEST)?;
    let check = |lease: &SignedJobLease| -> Test<u8> {
        let token = jobs.verify(lease)?;
        Ok(match jobs.upload::<Export>(&token, &sample) {
            Ok(_) => 1,
            Err(Error::StaleAttempt) => 4,
            Err(Error::LeaseExpired) => 3,
            Err(e) => return Err(e.into()),
        })
    };
    let replaced = check(a)?;
    let b = jobs.verify(b)?;
    let Heartbeat::Renewed(other) = jobs.heartbeat(&b, None)? else {
        return Err("cancel".into());
    };
    s.w.advance(Duration::from_secs(25))?;
    let live = check(&lease)?;
    jobs.cancel(s.w.people.ana, b.job())?;
    let stop = u8::from(matches!(
        jobs.heartbeat(&jobs.verify(&other)?, None)?,
        Heartbeat::Renewed(_)
    ));
    s.w.advance(Duration::from_secs(20))?;
    assert_eq!(
        vec![replaced, live, check(&lease)?, stale, stop],
        lean_vector(FENCED, "renewalVector")?
    );
    Ok(())
}

#[test]
fn signed_extensions_bind_the_payload_bytes_in_the_lean_vector() -> Test {
    use worth_jobs::{PluginSection, SectionSchema};
    let publisher = key("publisher")?;
    let mut declaration = spec("erp", &key("worker")?, ERP, 0x4552_5001);
    let marker = 0x7265_7669_6577_002a_u64;
    declaration.sections = vec![PluginSection::new("review", &marker)?];
    let signed = PluginManifest::new(declaration)?.sign_pq(&publisher)?;
    let column = worth_value::encode_column(&marker)?;
    let bytes = column.as_bytes();
    let start = signed
        .windows(bytes.len())
        .position(|w| w == bytes)
        .ok_or("extension")?;
    let verify = |body: &[u8]| {
        PluginManifest::verify_pq(
            body,
            publisher.verifying_key(),
            &[SectionSchema::of::<u64>("review")],
        )
    };
    let expected = lean_vector(PLUGIN_S8, "extensionVector")?;
    for offset in 0..bytes.len() {
        let mut changed = signed.clone();
        *changed.get_mut(start + offset).ok_or("byte")? ^= 1;
        assert_eq!(
            [
                u8::from(verify(&signed).is_ok()),
                u8::from(verify(&changed).is_ok())
            ]
            .as_slice(),
            expected
        );
    }
    Ok(())
}

#[test]
fn live_and_cancelled_results_stay_on_the_signed_branch_as_in_lean() -> Test {
    use super::staging_world::{feature, request, Staging};
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let (mut worker, rx) = s.worker::<Render>()?;
    request::<Render>(&s, branch, s.w.workload())?;
    worker.drain_due()?;
    let feature_lease = rx.try_recv()?;
    s.complete::<Render>(&feature_lease, 7)?;
    let local = s.pages_on(branch)? == [7];
    let crossed = !s.pages_on(MAIN)?.is_empty();
    request::<Render>(&s, MAIN, s.w.workload())?;
    worker.drain_due()?;
    s.complete::<Render>(&rx.try_recv()?, 9)?;
    assert_eq!(s.pages_on(MAIN)?, [9]);
    let reverse = s.pages_on(branch)?.contains(&9);
    let job = s.w.request(2, s.w.workload())?;
    worker.drain_due()?;
    s.w.jobs.cancel(s.w.people.ana, job)?;
    let cancelled = s.complete::<Render>(&rx.try_recv()?, 11);
    assert!(matches!(cancelled, Err(Error::JobEnded)));
    assert_eq!(
        [local, crossed, reverse, cancelled.is_ok()]
            .map(u8::from)
            .as_slice(),
        lean_vector(FENCED, "isolationVector")?
    );
    Ok(())
}

#[test]
fn answer_fences_match_at_completion_and_on_the_merge_result() -> Test {
    use super::answers::{direct, staged, Landing, Meanwhile};
    let observed = [
        direct(Meanwhile::Nothing)?,
        direct(Meanwhile::ThereAndBack)?,
        direct(Meanwhile::EditedAndUndone)?,
        staged(Landing::Clean)?,
        staged(Landing::OriginChanged)?,
        staged(Landing::CandidateChanged)?,
        staged(Landing::Revoked)?,
    ];
    assert_eq!(
        observed.map(u8::from).as_slice(),
        lean_vector(FENCED, "answerVector")?
    );
    Ok(())
}

#[test]
fn queued_and_renewed_leases_match_the_lean_deadline() -> Test {
    use worth_jobs::{Heartbeat, JobOptions};
    let mut observed = Vec::new();
    for (renew, at) in [(false, 59), (false, 60), (true, 60), (true, 80)] {
        let w = World::new()?;
        let (mut worker, leases) = w.worker()?;
        w.request_with(
            1,
            JobOptions {
                authority: w.workload(),
                timeout: LEASE,
                max_attempts: 3,
                deadline: Some(w.home.clock()?.checked_add_whole_micros(LEASE)?),
            },
        )?;
        w.advance(Duration::from_secs(30))?;
        worker.drain_due()?;
        let mut lease = leases.try_recv()?.lease;
        w.advance(Duration::from_secs(10))?;
        if renew {
            let Heartbeat::Renewed(next) = w.jobs.heartbeat(&w.jobs.verify(&lease)?, None)? else {
                return Err("unexpected cancellation".into());
            };
            lease = next;
        }
        w.advance(Duration::from_secs(at - 40))?;
        observed.push(verdict(&w, &lease)?);
    }
    assert_eq!(observed, lean_vector(FENCED, "deadlineVector")?);
    Ok(())
}

//! Keep live leases across successive changes, then replay them in seeded order.
use dst_court::Rng;
use worth_devtools::AdmissionWorld;
use worth_jobs::{Error, PluginHost, PluginManifest, PluginSection, SectionSchema};

use super::super::shop::{manifest, Row, Sync, JOB_ROW};
use super::{land, serve, Plugin, Shopfront};

impl Shopfront {
    fn upgrade(&mut self, version: u64) {
        let mut spec = manifest(&self.key);
        spec.version = version;
        let name = "mirror.capacity";
        spec.sections
            .push(PluginSection::new(name, &version).expect("capacity"));
        let signed = PluginManifest::new(spec)
            .and_then(|manifest| manifest.sign_pq(&self.publisher))
            .expect("signed");
        let verify = |body: &[u8]| {
            PluginManifest::verify_pq(
                body,
                self.publisher.verifying_key(),
                &[SectionSchema::of::<u64>(name)],
            )
        };
        let mut altered = signed.clone();
        let at = signed
            .windows(name.len())
            .position(|b| b == name.as_bytes())
            .expect("section");
        altered[at] ^= 1;
        assert!(matches!(verify(&altered), Err(Error::ManifestRefused)));
        let manifest = verify(&signed).expect("signed version");
        let installed = PluginHost::upgrade(&self.home, &self._keep.0, &self.id, manifest.clone())
            .expect("upgrade");
        assert!(PluginHost::upgrade(&self.home, &self._keep.0, &self.id, manifest).is_err());
        self.principal = installed.principal();
    }

    fn recover(&mut self) {
        let idp = &self._keep.0;
        PluginHost::suspend(&self.home, idp, &self.id).expect("suspend");
        assert!(PluginHost::open_session(&self.home, &self.id).is_err());
        let record = PluginHost::record(&self.home, &self.id)
            .expect("record")
            .expect("suspension");
        let forged = record.sign_recovery(&self.key).expect("self signature");
        let recover = |signature: &[u8]| {
            PluginHost::recover(
                &self.home,
                idp,
                &self.id,
                self.publisher.verifying_key(),
                signature,
            )
        };
        assert!(recover(&forged).is_err());
        let signature = record.sign_recovery(&self.publisher).expect("approval");
        self.principal = recover(&signature).expect("recovered").principal();
    }

    pub fn replay_generations(&mut self, seed: u64) {
        let mut rng = Rng::new(seed);
        let mut version = 1;
        for step in 0..6 {
            assert!(self.start_job(false).expect("dispatched"));
            let old = self.principal;
            if step == 0 || (step > 1 && rng.chance(1, 2)) {
                version += 1;
                self.upgrade(version);
            } else {
                self.recover();
            }
            assert_ne!(old, self.principal);
            (self.worker, self.sent) = serve(&self.jobs, &self.id);
        }
        assert!(self.start_job(false).expect("current dispatch"));
        let live = self.leases.pop().expect("live");
        let row = Row {
            key: JOB_ROW,
            seq: seed,
        };
        let complete = |lease: &worth_jobs::SignedJobLease| {
            self.jobs.verify(lease).and_then(|token| {
                self.jobs
                    .complete_job::<Sync>(token, &row, |d, out, _| land(d, out))
            })
        };
        while !self.leases.is_empty() {
            let stale = self.leases.swap_remove(rng.index(self.leases.len()));
            assert!(matches!(complete(&stale), Err(Error::RefusedAuthority)));
        }
        assert!(self.mirrors().expect("no stale landing").is_empty());
        complete(&live).expect("current landing");
        assert_eq!(self.mirrors().expect("mirror"), [(JOB_ROW, seed)]);
    }
}

#[test]
fn signed_changes_fence_every_older_mirror_lease() {
    Shopfront::open(Plugin::Honest, 1).replay_generations(1);
}

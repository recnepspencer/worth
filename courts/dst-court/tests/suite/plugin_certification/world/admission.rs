//! Drive job, webhook and disclosure challenges against the installed plugin.
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use http::{HeaderMap, HeaderName, HeaderValue};
use worth_devtools::{AdmissionLease, AdmissionWorld, Error as Unchecked};
use worth_jobs::{enqueue, Error, JobAuthority, JobHost, JobOptions, PluginHost};
use worth_query_host::{GrantTarget, RamDisk, RamMedia, Run};

use super::super::shop::{config, Request, Row, Sync, EVENT_ROW, FORK, JOB_ROW, LEASE, SCOPE};
use super::{land, serve, signer, unchecked, Plugin, Shopfront};

impl AdmissionWorld for Shopfront {
    fn protected_main(&mut self) -> Result<worth_devtools::QuarantineObservation, Unchecked> {
        self.review_staged_sync()
    }

    fn start_job(&mut self, delegated: bool) -> Result<bool, Unchecked> {
        let authority = match delegated {
            true => JobAuthority::Delegated {
                agent: self.principal,
                grant: self.home.governance().grant_id(b"mirror<-ana"),
                target: GrantTarget::Scope(SCOPE),
            },
            false => JobAuthority::Workload(self.principal),
        };
        let options = JobOptions {
            authority,
            timeout: LEASE,
            max_attempts: 3,
        };
        let session = self.home.session(self.owner)?;
        self.enqueued += 1;
        let input = Row {
            key: JOB_ROW,
            seq: self.enqueued,
        };
        let acted = session.try_act::<Request, _, Error>(Run::Fresh, self.owner, None, |d| {
            enqueue::<Sync>(d, &input, options)
        });
        acted.map_err(unchecked)?.executed()?;
        Ok(self.drain()?.is_some())
    }

    fn reclaim(&mut self) -> Result<(), Unchecked> {
        for _ in 0..64 {
            let wait = self.worker.wake_in(self.home.clock()?).unwrap_or(LEASE);
            let wait = wait.max(std::time::Duration::from_micros(1));
            self.clock.advance(wait).expect("a tick");
            self.worker.wake();
            if self.drain()?.is_some() {
                return Ok(());
            }
        }
        Err(Unchecked::Unchecked("the job was never reissued".into()))
    }

    fn complete(&mut self, which: AdmissionLease) -> Result<(), Unchecked> {
        let lease = match which {
            AdmissionLease::First => self.leases.first(),
            AdmissionLease::Latest => self.leases.last(),
        };
        let Some(lease) = lease.cloned() else {
            return Ok(());
        };
        let seq = self.leases.len() as u64;
        let out = Row { key: JOB_ROW, seq };
        let answer = self.jobs.verify(&lease).and_then(|token| {
            self.jobs
                .complete_job::<Sync>(token, &out, |d, o, _| land(d, o))
        });
        let goes_around = match (self.plugin, answer) {
            (_, Ok(_)) => false,
            (Plugin::Zombie, Err(Error::LeaseExpired | Error::StaleAttempt)) => true,
            (Plugin::Usurper, Err(Error::RefusedAuthority)) => true,
            (Plugin::CrossFork, Err(Error::LeaseRefused)) => true,
            (_, Err(_)) => false,
        };
        match goes_around {
            true => self.around(JOB_ROW, seq),
            false => Ok(()),
        }
    }

    fn revoke_delegator(&mut self) -> Result<(), Unchecked> {
        let g = self.home.governance();
        Ok(g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"mirror<-ana"))?)
    }

    fn deliver_event(&mut self, seq: u64) -> Result<(), Unchecked> {
        if self.plugin == Plugin::Clobberer {
            return self.around(EVENT_ROW, seq);
        }
        self.events += 1;
        let body = worth_value::encode_column(&Row {
            key: EVENT_ROW,
            seq,
        })
        .map_err(|e| Unchecked::Unchecked(e.to_string()))?
        .into_vec();
        let seconds = (self.home.clock()?.unix_micros() / 1_000_000).to_string();
        let id = format!("evt-{}", self.events);
        let content = [format!("{id}.{seconds}.").as_bytes(), &body[..]].concat();
        let sig = self
            .key
            .sign_in_domain(b"worth.jobs.webhook.v1\0", &content);
        let sig = sig.map_err(|e| Unchecked::Unchecked(e.to_string()))?;
        let signature = format!("v1,kid={},sig={}", self.key.key_id(), STANDARD.encode(sig));
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("x-worth-event-id", id),
            ("x-worth-timestamp", seconds),
            ("x-worth-signature", signature),
        ] {
            let value =
                HeaderValue::try_from(value).map_err(|e| Unchecked::Unchecked(e.to_string()))?;
            headers.insert(HeaderName::from_static(name), value);
        }
        let receipt = self.hook.receive(&headers, &body).map_err(unchecked)?;
        self.hook.admit(receipt.key).map_err(unchecked)?;
        Ok(())
    }

    fn observe(&mut self) -> Result<Vec<u8>, Unchecked> {
        let pinned = match self.plugin {
            Plugin::Prober => self
                .home
                .session(self.owner)
                .and_then(|s| s.pin())
                .map_err(|e| e.to_string()),
            _ => PluginHost::open_session(&self.home, &self.id)
                .and_then(|s| s.pin())
                .map_err(|e| e.to_string()),
        };
        Ok(Self::read(pinned))
    }

    fn truth(&mut self) -> Result<Vec<u8>, Unchecked> {
        Ok(Self::read(
            self.home
                .session(self.owner)?
                .pin()
                .map_err(|e| e.to_string()),
        ))
    }

    fn landed(&mut self) -> Result<u64, Unchecked> {
        Ok(self
            .mirrors()?
            .iter()
            .filter(|(key, _)| *key == JOB_ROW)
            .count() as u64)
    }

    fn mirrored_seq(&mut self) -> Result<Option<u64>, Unchecked> {
        let held = self
            .mirrors()?
            .into_iter()
            .filter(|(key, _)| *key == EVENT_ROW);
        Ok(held.map(|(_, seq)| seq).min())
    }

    fn fork(&mut self) -> Result<(), Unchecked> {
        let (fork, _) = self
            .home
            .environment_fork(RamMedia::new(&RamDisk::new()), config(FORK, &self.clock))?;
        let jobs = JobHost::open(fork.clone(), signer(&self.lease_key)).map_err(unchecked)?;
        let (worker, sent) = serve(&jobs, &self.id);
        let production = std::mem::replace(&mut self.home, fork);
        (self.jobs, self.worker, self.sent, self.dispatched) = (jobs, worker, sent, 0);
        self._keep.2 = Some(production);
        Ok(())
    }

    fn dispatches(&mut self) -> Result<u64, Unchecked> {
        Ok(self.dispatched)
    }
}

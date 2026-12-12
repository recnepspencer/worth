//! Operator handles. Public transport methods carry authenticated protocol
//! messages only. A status report confers no authority to answer a reader.
mod read;
use super::{backup, Core, Home};
use crate::schema::Lowered;
use crate::{
    Ability, Error, GrantTarget, HomeId, PrincipalId, ReplicaPoint, ReplicaStatus, ScopeKey, MAIN,
};
pub use read::ReplicaConnection;
pub(crate) use read::Route;
use std::{marker::PhantomData, sync::Arc};
use worth_id::{derive, Domain};
use worth_query_decl::{ProgramDecl, WorthProgram};
use worth_relational::{Reader, Replica};
use worth_store::{MatchedPrefix, ReplicaBinding, ReplicaTransfer, ReseedReason, StoreSource};

type Digest = [u8; 32];

/// Trusted deployment inputs. Use a separate random 32-byte channel key
/// for each member generation and pin both leaf certificates.
#[derive(Clone)]
pub struct ReplicaSite {
    deployment: Digest,
    member: Digest,
    generation: u64,
    key: Arc<zeroize::Zeroizing<Digest>>,
    source: Digest,
    destination: Arc<[u8]>,
    ability: Ability,
}
impl ReplicaSite {
    pub fn new(
        deployment: Digest,
        member: Digest,
        generation: u64,
        ability: Ability,
        key: Digest,
        (source, destination): (&[u8], &[u8]),
    ) -> Result<Self, Error> {
        if source.is_empty()
            || destination.is_empty()
            || source == destination
            || generation == 0
            || key == [0; 32]
            || !matches!(ability, Ability::Custom(_))
        {
            return Err(Error::ReplicaRole);
        }
        Ok(Self {
            deployment,
            member,
            generation,
            ability,
            key: Arc::new(zeroize::Zeroizing::new(key)),
            source: Self::pin(source),
            destination: destination.into(),
        })
    }
    fn pin(der: &[u8]) -> Digest {
        derive(Domain::RecoveryLineage, &[b"replica peer", der])
    }
    pub fn matches_source(&self, der: &[u8]) -> bool {
        self.source == Self::pin(der)
    }
    pub fn destination_certificate(&self) -> &[u8] {
        &self.destination
    }
    pub fn challenge(&self) -> Result<Digest, Error> {
        use crate::{KeyProvider, LocalKmsProvider};
        let mut nonce = [0; 32];
        LocalKmsProvider::from_master_key(**self.key).fill_random(&mut nonce)?;
        Ok(nonce)
    }
    /// The Home grant scope is independent of branch or data scopes.
    pub fn target(&self, home: HomeId) -> GrantTarget {
        GrantTarget::Scope(ScopeKey::new(
            worth_id::Derivation::new(Domain::RecoveryLineage)
                .framed(b"replication grant")
                .fixed(&home.to_bytes())
                .fixed(&self.member)
                .word(),
        ))
    }
    fn bind(&self, home: HomeId, program: &ProgramDecl) -> Result<ReplicaBinding, Error> {
        let Ability::Custom(slot) = self.ability else {
            return Err(Error::ReplicaRole);
        };
        if !program.parts().abilities.iter().any(|set| {
            set.abilities()
                .iter()
                .any(|&(id, name)| id == slot && name == "replicate")
        }) {
            return Err(Error::ReplicaRole);
        }
        let release = backup::release(program, self.deployment);
        let lineage = worth_relational::recovery_lineage(home, self.deployment);
        let channel = derive(
            Domain::RecoveryLineage,
            &[
                b"worth/1 WAL source to read replica",
                &home.to_bytes(),
                &lineage,
                &release,
                &self.member,
                &self.generation.to_be_bytes(),
                &self.source,
                &Self::pin(&self.destination),
                &slot.get().to_le_bytes(),
                self.key.as_ref().as_ref(),
            ],
        );
        Ok(ReplicaBinding {
            lineage,
            release,
            member: self.member,
            generation: self.generation,
            channel,
            authority: Replica::authority(&self.key),
        })
    }
    fn import_tag(&self, channel: Digest, token: Digest, previous: Digest, data: &[u8]) -> Digest {
        derive(
            Domain::RecoveryRange,
            &[
                b"import",
                self.key.as_ref().as_ref(),
                &channel,
                &token,
                &previous,
                data,
            ],
        )
    }
    fn tag(&self, domain: &[u8], channel: &Digest, data: &[u8]) -> Digest {
        derive(
            Domain::RecoveryRange,
            &[domain, self.key.as_ref().as_ref(), channel, data],
        )
    }
    pub fn connection(channel: Digest, client: Digest, server: Digest) -> Digest {
        Replica::connection(channel, client, server)
    }
    pub fn session_key(&self, channel: Digest, connection: Digest, direction: u8) -> Digest {
        self.tag(
            b"worth/1 WAL directional key",
            &channel,
            &[connection.as_slice(), &[direction]].concat(),
        )
    }
    fn authorize(&self, core: &Core, principal: PrincipalId) -> Result<(), Error> {
        core.admit(crate::FrontDoorOp::Read)?;
        if core.rel.principal_status(principal)? != crate::PrincipalStatus::Active {
            return Err(Error::ReplicaRole);
        }
        let view = core.open_view(MAIN, Reader::new(principal), None)?;
        if !view
            .view
            .permits(self.ability, self.target(core.config.home))?
        {
            return Err(Error::ReplicaRole);
        }
        Ok(())
    }
}

pub struct ReplicaSource<'a, P> {
    home: &'a Home<P>,
    site: ReplicaSite,
    binding: ReplicaBinding,
}
impl<P: WorthProgram> Home<P> {
    pub fn replica_source(&self, site: ReplicaSite) -> Result<ReplicaSource<'_, P>, Error> {
        let binding = site.bind(self.core.config.home, &self.core.program)?;
        Ok(ReplicaSource {
            home: self,
            site,
            binding,
        })
    }
}
impl<P> ReplicaSource<'_, P> {
    /// Last reseed request for the active member, retained across disconnect.
    pub fn reseed_reason(&self) -> Result<Option<ReseedReason>, Error> {
        Ok(self
            .home
            .core
            .replica_reseed
            .lock()?
            .get(&self.channel())
            .copied())
    }
    pub fn released_rows(&self) -> u64 {
        self.home
            .core
            .released_rows
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn channel(&self) -> Digest {
        self.binding.channel
    }
    pub fn authorize(&self, principal: PrincipalId) -> Result<(), Error> {
        self.site.authorize(&self.home.core, principal)
    }
    fn token(&self, point: ReplicaPoint) -> Digest {
        derive(
            Domain::Cursor,
            &[
                b"replica resume",
                self.home.core.config.cursor_secret(),
                &self.binding.channel,
                &point.to_bytes(),
            ],
        )
    }
    fn resume(&self, bytes: &[u8]) -> Result<Option<MatchedPrefix>, Error> {
        if bytes.is_empty() {
            return Ok(None);
        }
        let (token, body) = bytes.split_first_chunk::<32>().ok_or(Error::ReplicaRole)?;
        let point = ReplicaPoint::from_bytes(body)?;
        if self.token(point) != *token {
            return Err(Error::ReplicaRole);
        }
        Ok(Some(self.home.core.rel.store().match_replica(point)?))
    }
    /// Verify the source's retained WAL tip independently of a peer receipt.
    pub fn verify_tail(&self) -> Result<(), Error> {
        Ok(self.home.core.rel.store().verify_replica_tail()?)
    }
    pub fn next(
        &self,
        principal: PrincipalId,
        resume: &[u8],
    ) -> Result<Option<ReplicaShipment>, Error> {
        self.authorize(principal)?;
        let after = self.resume(resume)?;
        let Some(transfer) = self.home.core.rel.replica_transfer(
            self.binding,
            self.site.deployment,
            after.map(MatchedPrefix::point),
        )?
        else {
            return Ok(None);
        };
        self.authorize(principal)?;
        Ok(Some(ReplicaShipment {
            transfer,
            channel: self.channel(),
            previous: [0; 32],
            principal,
        }))
    }
    pub fn part(&self, shipment: &mut ReplicaShipment) -> Result<(Vec<u8>, bool), Error> {
        if shipment.channel != self.channel() {
            return Err(Error::ReplicaRole);
        }
        self.authorize(shipment.principal)?;
        let (bytes, last) = shipment.transfer.part()?;
        let token = if last {
            self.token(shipment.point())
        } else {
            [0; 32]
        };
        let body = [&[u8::from(last)][..], &bytes].concat();
        let tag = self
            .site
            .import_tag(self.channel(), token, shipment.previous, &body);
        shipment.previous = tag;
        Ok(([token.as_slice(), &tag, &body].concat(), last))
    }
}
pub struct ReplicaShipment {
    transfer: ReplicaTransfer,
    channel: Digest,
    previous: Digest,
    principal: PrincipalId,
}
impl ReplicaShipment {
    pub fn point(&self) -> ReplicaPoint {
        self.transfer.point()
    }
}

#[derive(Default)]
pub struct ReplicaInbox {
    stage: worth_store::ReplicaStage,
    previous: Digest,
}

struct Follower {
    rel: Replica,
    lowered: Lowered,
    site: ReplicaSite,
    channel: Digest,
}
pub struct ReadReplica<P> {
    inner: Arc<Follower>,
    program: PhantomData<fn() -> P>,
}
impl<P> Clone for ReadReplica<P> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            program: PhantomData,
        }
    }
}
impl<P> ReadReplica<P> {
    pub const MAX_PART: usize = ReplicaTransfer::MAX_PART + 65;
    pub(crate) fn open(
        source: StoreSource,
        config: worth_relational::HomeConfig,
        home: HomeId,
        program: &ProgramDecl,
        lowered: Lowered,
        site: ReplicaSite,
    ) -> Result<Self, Error> {
        let binding = site.bind(home, program)?;
        let rel = Replica::open(
            source,
            lowered.schema.clone(),
            config,
            site.deployment,
            binding,
        )?;
        Ok(Self {
            inner: Arc::new(Follower {
                rel,
                lowered,
                site,
                channel: binding.channel,
            }),
            program: PhantomData,
        })
    }
    pub fn status(&self) -> Result<ReplicaStatus, Error> {
        Ok(self.inner.rel.status()?)
    }
    pub fn channel(&self) -> Digest {
        self.inner.channel
    }
    pub fn site(&self) -> &ReplicaSite {
        &self.inner.site
    }
    pub fn resume(&self) -> Result<Vec<u8>, Error> {
        Ok(self
            .inner
            .rel
            .resume()?
            .map_or_else(Vec::new, |(point, token)| {
                [token.as_slice(), &point.to_bytes()].concat()
            }))
    }
    pub fn receive(
        &self,
        inbox: &mut ReplicaInbox,
        packet: &[u8],
    ) -> Result<Option<ReplicaPoint>, Error> {
        let (token, rest) = packet.split_first_chunk::<32>().ok_or(Error::ReplicaRole)?;
        let (tag, body) = rest.split_first_chunk::<32>().ok_or(Error::ReplicaRole)?;
        if packet.len() > Self::MAX_PART
            || *tag
                != self
                    .site()
                    .import_tag(self.channel(), *token, inbox.previous, body)
        {
            return Err(Error::ReplicaRole);
        }
        match body {
            [0, bytes @ ..] => {
                self.inner.rel.stage(&mut inbox.stage, bytes)?;
                inbox.previous = *tag;
                Ok(None)
            }
            [1, bytes @ ..] => {
                let stage = std::mem::take(inbox).stage;
                Ok(Some(self.inner.rel.receive(stage, bytes, *token)?))
            }
            _ => Err(Error::ReplicaRole),
        }
    }
    pub fn apply(&self) -> Result<(), Error> {
        Ok(self.inner.rel.apply()?)
    }
    pub fn require_reseed(&self, reason: ReseedReason) -> Result<(), Error> {
        Ok(self.inner.rel.require_reseed(reason)?)
    }
}

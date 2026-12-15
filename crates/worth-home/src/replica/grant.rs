//! A signed request names exactly one row. Even the lower API never lends
//! the follower's ReadView. Opening a new stream burns the previous challenge.
use super::{Replica, ReplicaPoint};
use worth_authz::{Ability, PurposeId};
use worth_id::{derive, BranchId, Domain, EntityId, SchemaAspectId};
use worth_relational::{DisclosedFields, Error, ReadView, Reader};
use worth_value::{
    decode_admitted, encode_column, DecodeBudget, KeyProvider, LocalKmsProvider, Timestamp,
};

type Digest = [u8; 32];
type Body = (
    ((Digest, u64), (Vec<u8>, Digest)),
    ((EntityId, Option<u32>), (u64, (EntityId, (i64, i64)))),
);
#[derive(Default)]
pub(super) enum Stream {
    #[default]
    Closed,
    Challenge(Digest),
    Active(Digest, u64),
}

pub struct ReplicaGrant {
    view: ReadView,
    id: EntityId,
}
impl ReplicaGrant {
    pub fn row(&self) -> EntityId {
        self.id
    }
    pub fn fields(self, aspects: &[SchemaAspectId]) -> Result<Option<DisclosedFields>, Error> {
        self.view.fields(self.id, aspects)
    }
    pub fn encode(
        view: &ReadView,
        point: ReplicaPoint,
        connection: Digest,
        sequence: u64,
        id: EntityId,
        expiry: i64,
    ) -> Result<Vec<u8>, Error> {
        let actor = view.audience();
        let body: Body = (
            (
                (connection, sequence),
                (point.to_bytes(), view.posture()?.bytes()),
            ),
            (
                (actor.principal(), actor.purpose().map(PurposeId::get)),
                (
                    actor.branch().get(),
                    (id, (actor.at().unix_micros(), expiry)),
                ),
            ),
        );
        Ok(encode_column(&body)?.into_vec())
    }
}
impl Replica {
    pub fn authority(key: &Digest) -> Digest {
        derive(Domain::RecoveryLineage, &[b"read grant key", key])
    }
    pub fn connection(channel: Digest, client: Digest, server: Digest) -> Digest {
        derive(
            Domain::RecoveryLineage,
            &[b"replica connection", &channel, &client, &server],
        )
    }
    pub fn challenge(&self, key: &Digest) -> Result<Digest, Error> {
        if Self::authority(key) != self.binding.authority {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let mut nonce = [0; 32];
        LocalKmsProvider::from_master_key(*key).fill_random(&mut nonce)?;
        *self.stream.lock().map_err(|_| Error::Poisoned)? = Stream::Challenge(nonce);
        Ok(nonce)
    }
    pub fn connected(&self, nonce: Digest, server: Digest) -> Result<(), Error> {
        let mut stream = self.stream.lock().map_err(|_| Error::Poisoned)?;
        let Stream::Challenge(client) = *stream else {
            return Err(worth_store::Error::ReplicaRole.into());
        };
        if nonce != client {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        *stream = Stream::Active(Self::connection(self.binding.channel, client, server), 0);
        Ok(())
    }
    pub fn follows(&self, id: Digest) -> bool {
        self.stream
            .lock()
            .is_ok_and(|s| matches!(*s,Stream::Active(active,_) if active==id))
    }
    pub fn disconnect(&self, id: Digest) {
        if let Ok(mut stream) = self.stream.lock()
            && matches!(*stream,Stream::Active(active,_) if active==id)
        {
            *stream = Stream::Closed;
        }
    }
    pub fn admit(&self, key: &Digest, request: &[u8]) -> Result<ReplicaGrant, Error> {
        let (digest, body) = request
            .split_first_chunk::<32>()
            .ok_or(worth_store::Error::ReplicaRole)?;
        if Self::authority(key) != self.binding.authority
            || *digest
                != derive(
                    Domain::RecoveryRange,
                    &[b"single read", key, &self.binding.channel, body],
                )
        {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let (
            ((bound, sequence), (point, posture)),
            ((principal, purpose), (branch, (id, (at, expiry)))),
        ): Body = decode_admitted(body, DecodeBudget::STORED)?;
        {
            let mut stream = self.stream.lock().map_err(|_| Error::Poisoned)?;
            let Stream::Active(active, last) = &mut *stream else {
                return Err(worth_store::Error::ReplicaRole.into());
            };
            if *active != bound || sequence <= *last {
                return Err(worth_store::Error::ReplicaRole.into());
            }
            *last = sequence;
        }
        if expiry <= at || self.clock.sample()?.timestamp().unix_micros() >= expiry {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let reader = Reader::new(principal).for_purpose(purpose.map(PurposeId::new));
        let view = self.admitted_view(
            ReplicaPoint::from_bytes(&point)?,
            BranchId::new(branch),
            reader,
            Timestamp::from_unix_micros(at),
        )?;
        view.require_on_branch(Ability::Enter)?;
        if view.posture()?.bytes() != posture {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        Ok(ReplicaGrant { view, id })
    }
}

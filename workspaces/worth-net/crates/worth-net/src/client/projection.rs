use std::{collections::BTreeMap, marker::PhantomData, time::Duration};

use http::uri::PathAndQuery;
use serde::{de::DeserializeOwned, Serialize};
use tokio::time::Instant;
use zeroize::Zeroizing;

use super::{
    FramedRpcResponse, ProjectionCache, ProjectionCacheError, ProjectionLeaseRequest,
    WorthNetClient, WorthNetClientError,
};
use crate::{
    projection::{
        ProjectionCursor, ProjectionFrame, ProjectionFreshnessPolicy, ProjectionLease,
        ProjectionRequest, ProjectionRevocationReason,
    },
    wire::{bounded_json, MAX_PAYLOAD_BYTES},
};

#[derive(Clone, Copy, Debug)]
pub struct ProjectionClientPolicy {
    pub signer: [u8; 32],
    pub maximum_ttl: Duration,
}

/// A framed projection subscription and its independently expiring client view.
pub struct ProjectionStream<Q> {
    response: Option<FramedRpcResponse>,
    challenge: Option<ProjectionLeaseRequest>,
    current: Option<(ProjectionCursor, ProjectionLease)>,
    cache: ProjectionCache<String>,
    row: PhantomData<fn() -> Q>,
}

impl WorthNetClient {
    pub async fn open_projection<Row>(
        &self,
        path: PathAndQuery,
        query: impl Serialize,
        freshness: ProjectionFreshnessPolicy,
        policy: ProjectionClientPolicy,
        deadline: Instant,
    ) -> Result<ProjectionStream<Row>, ProjectionStreamError> {
        let challenge = ProjectionLeaseRequest::new()?;
        let request = ProjectionRequest {
            query,
            freshness,
            challenge: challenge.challenge(),
        };
        let bytes = bounded_json(&request, MAX_PAYLOAD_BYTES)
            .map_err(|_| ProjectionStreamError::Protocol)?;
        let response = self.open_rpc(path, &bytes, deadline).await?;
        Ok(ProjectionStream {
            response: Some(response),
            challenge: Some(challenge),
            current: None,
            cache: ProjectionCache::new(policy.signer, policy.maximum_ttl),
            row: PhantomData,
        })
    }
}

impl<Q: DeserializeOwned + Serialize> ProjectionStream<Q> {
    pub async fn next_frame(
        &mut self,
        deadline: Instant,
    ) -> Result<Option<ProjectionFrame<Q>>, ProjectionStreamError> {
        let Some(response) = self.response.as_mut() else {
            return Ok(None);
        };
        let bytes = match response.next_frame(deadline).await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                self.response = None;
                return Ok(None);
            }
            Err(error) => {
                self.response = None;
                return Err(error.into());
            }
        };
        let accepted = serde_json::from_slice(&bytes)
            .map_err(|_| ProjectionStreamError::Protocol)
            .and_then(|frame| {
                self.apply_frame(&frame)?;
                Ok(Some(frame))
            });
        if accepted.is_err() {
            self.response = None;
            self.cache.expire_now();
        }
        accepted
    }

    fn apply_frame(&mut self, frame: &ProjectionFrame<Q>) -> Result<(), ProjectionStreamError> {
        match frame {
            ProjectionFrame::Snapshot {
                rows,
                cursor,
                lease,
            } => {
                let challenge = self
                    .challenge
                    .take()
                    .ok_or(ProjectionStreamError::Protocol)?;
                self.cache
                    .replace_snapshot(challenge, lease, encode_rows(rows)?)?;
                self.current = Some((cursor.clone(), lease.clone()));
            }
            ProjectionFrame::Delta {
                peer_seq,
                lease,
                upserts,
                withdraws,
                cursor,
            } => {
                let (previous, admitted_lease) = self
                    .current
                    .as_ref()
                    .ok_or(ProjectionStreamError::Protocol)?;
                if previous.peer_seq().checked_add(1) != Some(*peer_seq)
                    || cursor.peer_seq() != *peer_seq
                    || admitted_lease != lease
                    || (upserts.is_empty() && withdraws.is_empty())
                {
                    return Err(ProjectionStreamError::Protocol);
                }
                self.cache
                    .apply(encode_rows(upserts)?, withdraws.iter().cloned())?;
                self.current = Some((cursor.clone(), lease.clone()));
            }
            ProjectionFrame::Heartbeat { lease } => {
                if !self
                    .current
                    .as_ref()
                    .is_some_and(|(_, active)| active == lease)
                {
                    return Err(ProjectionStreamError::Protocol);
                }
                self.cache.apply(BTreeMap::new(), [])?;
            }
            ProjectionFrame::Revoked { reason } => {
                self.response = None;
                if *reason == ProjectionRevocationReason::LeaseExpired {
                    self.cache.expire_now();
                } else {
                    self.cache.revoke();
                }
            }
            ProjectionFrame::Lagged { .. } => {
                self.response = None;
                self.cache.expire_now();
            }
        }
        Ok(())
    }

    pub fn cursor(&self) -> Option<&ProjectionCursor> {
        self.current.as_ref().map(|(cursor, _)| cursor)
    }

    pub fn read(&self, key: &str) -> Result<Option<Q>, ProjectionStreamError> {
        self.cache
            .read(&key.to_owned())?
            .map(|row| serde_json::from_slice(&row).map_err(|_| ProjectionStreamError::Protocol))
            .transpose()
    }

    pub async fn close(self) {
        drop(self.response);
        self.cache.close().await;
    }
}

fn encode_rows<Q: Serialize>(
    rows: &BTreeMap<String, Q>,
) -> Result<BTreeMap<String, Zeroizing<Vec<u8>>>, ProjectionStreamError> {
    rows.iter()
        .map(|(key, row)| {
            let bytes = bounded_json(row, MAX_PAYLOAD_BYTES)
                .map_err(|_| ProjectionStreamError::Protocol)?;
            Ok((key.clone(), Zeroizing::new(bytes)))
        })
        .collect()
}

#[derive(Debug)]
pub enum ProjectionStreamError {
    Transport(WorthNetClientError),
    Cache(ProjectionCacheError),
    Protocol,
}

impl From<WorthNetClientError> for ProjectionStreamError {
    fn from(error: WorthNetClientError) -> Self {
        Self::Transport(error)
    }
}

impl From<ProjectionCacheError> for ProjectionStreamError {
    fn from(error: ProjectionCacheError) -> Self {
        Self::Cache(error)
    }
}

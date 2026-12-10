//! Live change streams as server-sent events. A stream follows the
//! session's branch through `Session::subscribe_changes`: `on_dirty` only
//! wakes the pump, which polls the disclosed deltas off the request's task.
//! A commit whose changes the principal may not see yields no event at all.
//! A stream opened by a principal holding `Read` on the branch itself
//! checks that authority again before every poll; losing it ends the
//! stream (`event: end`), as does the server's drain, so the client
//! re-subscribes under its new rights or elsewhere. A principal reading
//! through scope grants alone needs no end: each poll discloses under its
//! rights at that poll, so a revoked scope simply falls silent.

use std::sync::Arc;

use bytes::Bytes;
use tokio::sync::{mpsc, watch, Notify};
use worth_query_host::{
    BranchId, ChangeDelivery, ChangeKind, ChangeStream, CommitId, Error as HostError, ReadAccess,
    RowChange, Session,
};

use crate::admission::{drained, AdmissionPermit, AdmissionSnapshot};
use crate::message::entity_hex;
use crate::problem::{quoted, ProblemDetails, ProblemKind};

/// One subscribed stream and what it was opened under.
pub(crate) struct LiveStream<P> {
    session: Session<P>,
    stream: ChangeStream,
    branch: BranchId,
    /// Whether the principal held `Read` on the branch at open.
    branch_read: bool,
}

/// What one poll yields.
enum Step {
    Events(Vec<Bytes>),
    End(&'static str),
}

fn event(name: &str, data: &str) -> Bytes {
    Bytes::from(format!("event: {name}\ndata: {data}\n\n"))
}

fn change(change: &RowChange) -> Bytes {
    let kind = match change.kind {
        ChangeKind::Inserted => "\"inserted\"".to_owned(),
        ChangeKind::Updated { aspect_mask } => format!("\"updated\",\"aspect_mask\":{aspect_mask}"),
        ChangeKind::Removed => "\"removed\"".to_owned(),
    };
    let data = format!(
        "{{\"entity\":\"{}\",\"row\":{},\"kind\":{kind}}}",
        entity_hex(change.entity),
        quoted(change.row)
    );
    event("change", &data)
}

impl<P> LiveStream<P> {
    /// Subscribes `session` (already on its branch), waking `wake` on each
    /// commit; refused with `412` when the head is not `expected`.
    pub(crate) fn open(
        session: Session<P>,
        expected: Option<CommitId>,
        wake: &Arc<Notify>,
    ) -> Result<Self, ProblemDetails> {
        let host = |error: HostError| ProblemDetails::from_host(&error);
        let stream = session.subscribe_changes().map_err(host)?;
        let woken = wake.clone();
        stream.on_dirty(move || woken.notify_one()).map_err(host)?;
        let pinned = session.pin().map_err(host)?;
        if expected.is_some_and(|head| head != pinned.commit()) {
            return Err(ProblemKind::PreconditionFailed.into());
        }
        let branch = pinned.branch();
        Ok(Self {
            branch_read: session.branches().switch(branch).is_ok(),
            branch,
            session,
            stream,
        })
    }

    /// The events since the last poll, or why the stream ends. Blocks.
    fn poll(&mut self) -> Step {
        if self.branch_read && self.session.branches().switch(self.branch).is_err() {
            return Step::End("revoked");
        }
        match self.stream.poll() {
            Ok(ChangeDelivery::Changes(changes)) => {
                Step::Events(changes.iter().map(change).collect())
            }
            Ok(ChangeDelivery::Lagged { missed }) => {
                Step::Events(vec![event("lagged", &format!("{{\"missed\":{missed}}}"))])
            }
            Err(_) => Step::End("unavailable"),
        }
    }
}

fn end(reason: &str) -> Bytes {
    event("end", &format!("{{\"reason\":{}}}", quoted(reason)))
}

/// Pumps `live` into `frames` until the client hangs up, the gate drains
/// or the stream ends; holds `permit` for exactly that long.
pub(crate) async fn pump<P: 'static>(
    live: LiveStream<P>,
    wake: Arc<Notify>,
    mut gate: watch::Receiver<AdmissionSnapshot>,
    frames: mpsc::Sender<Bytes>,
    permit: AdmissionPermit,
) {
    let mut live = Some(live);
    while let Some(mut current) = live.take() {
        tokio::select! {
            biased;
            () = drained(&mut gate) => {
                if frames.send(end("drained")).await.is_err() {
                    // The client is gone already.
                }
                break;
            }
            () = frames.closed() => break,
            () = wake.notified() => {}
        }
        let Ok((back, step)) = tokio::task::spawn_blocking(move || {
            let step = current.poll();
            (current, step)
        })
        .await
        else {
            break;
        };
        match step {
            Step::Events(events) => {
                for frame in events {
                    if frames.send(frame).await.is_err() {
                        break;
                    }
                }
                live = Some(back);
            }
            Step::End(reason) => {
                if frames.send(end(reason)).await.is_err() {
                    // The client is gone already.
                }
            }
        }
    }
    drop(permit);
}

//! A typed live handle with an unbroken delivery fence around evaluation.
use crate::Error;
use std::sync::Arc;
use worth_query_decl::lowering::WorthQuery;
use worth_query_decl::Timestamp;
use worth_query_host::{DisclosureFingerprint, Live, LiveDelivery, LiveStreamController};

type Evaluation<T> = Result<(T, Option<Timestamp>), Error>;
pub struct LiveSource<T> {
    poll: Box<dyn FnMut() -> Evaluation<T> + Send>,
    fence: LiveDelivery,
}

struct Handle<P, Q: WorthQuery, F>(Live<P, Q, F>);

impl<P, Q: WorthQuery, F> Drop for Handle<P, Q, F> {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl<T> LiveSource<T> {
    pub fn new<P: 'static, Q: WorthQuery, F: 'static>(
        controller: Arc<LiveStreamController<P>>,
        live: Live<P, Q, F>,
        wake: impl Fn() + Send + Sync + 'static,
        mut evaluate: impl FnMut(&mut Live<P, Q, F>) -> Result<T, Error> + Send + 'static,
    ) -> Result<Self, Error>
    where
        Live<P, Q, F>: Send,
    {
        live.on_dirty(wake)?;
        let fence = live.delivery()?;
        let mut handle = Handle(live);
        Ok(Self {
            fence,
            poll: Box::new(move || {
                // Keep the audience available for other projections.
                let _keep = &controller;
                let live = &mut handle.0;
                let change = evaluate(live)?;
                let boundary = live.next_posture_boundary()?;
                Ok((change, boundary))
            }),
        })
    }

    /// The host graph's next paced change or retry, on the reactor clock.
    pub fn wake_deadline(&self) -> Option<Timestamp> {
        self.fence.wake_deadline()
    }

    pub fn posture(&self) -> Result<Option<DisclosureFingerprint>, Error> {
        Ok(self.fence.posture()?)
    }
    pub fn evaluate(&mut self) -> Evaluation<T> {
        self.fence.posture()?.ok_or(Error::Unauthorized)?;
        let update = (self.poll)()?;
        self.fence.posture()?.ok_or(Error::Unauthorized)?;
        Ok(update)
    }
}

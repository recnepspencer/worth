//! A typed live handle with an unbroken delivery fence around evaluation.
use crate::Error;
use std::sync::Arc;
#[cfg(feature = "http")]
use worth_query_decl::lowering::FieldType;
use worth_query_decl::lowering::WorthQuery;
use worth_query_decl::Timestamp;
#[cfg(feature = "http")]
use worth_query_host::LiveGroup;
use worth_query_host::{LiveDelivery, LivePage, LiveStreamController};

type Evaluation<T> = Result<(T, Option<Timestamp>), Error>;
pub struct LiveSource<T> {
    poll: Box<dyn FnMut() -> Evaluation<T> + Send>,
    fence: LiveDelivery,
}

struct Handle<P, Q: WorthQuery>(LivePage<P, Q>);

impl<P, Q: WorthQuery> Drop for Handle<P, Q> {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[cfg(feature = "http")]
struct GroupHandle<P, Q: WorthQuery, K: FieldType + Ord>(LiveGroup<P, Q, K>);

#[cfg(feature = "http")]
impl<P, Q: WorthQuery, K: FieldType + Ord> Drop for GroupHandle<P, Q, K> {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl<T> LiveSource<T> {
    fn attach<P: 'static, Q: WorthQuery, H: Send + 'static>(
        keep: impl Send + 'static,
        mut handle: H,
        live_of: fn(&H) -> &LivePage<P, Q>,
        wake: impl Fn() + Send + Sync + 'static,
        mut evaluate: impl FnMut(&mut H) -> Result<T, Error> + Send + 'static,
    ) -> Result<Self, Error> {
        live_of(&handle).on_dirty(wake)?;
        let fence = live_of(&handle).delivery()?;
        Ok(Self {
            fence,
            poll: Box::new(move || {
                // Keep the audience available for other projections.
                let _keep = &keep;
                let change = evaluate(&mut handle)?;
                let boundary = live_of(&handle).next_posture_boundary()?;
                Ok((change, boundary))
            }),
        })
    }

    pub fn new<P: 'static, Q: WorthQuery>(
        controller: Arc<LiveStreamController<P>>,
        live: LivePage<P, Q>,
        wake: impl Fn() + Send + Sync + 'static,
        mut evaluate: impl FnMut(&mut LivePage<P, Q>) -> Result<T, Error> + Send + 'static,
    ) -> Result<Self, Error>
    where
        LivePage<P, Q>: Send,
    {
        Self::attach(
            controller,
            Handle(live),
            |h| &h.0,
            wake,
            move |h| evaluate(&mut h.0),
        )
    }

    #[cfg(feature = "http")]
    pub(crate) fn new_group<P: 'static, Q: WorthQuery, K: FieldType + Ord + Send + 'static>(
        controller: impl Send + 'static,
        live: LiveGroup<P, Q, K>,
        wake: impl Fn() + Send + Sync + 'static,
        mut evaluate: impl FnMut(&mut LiveGroup<P, Q, K>) -> Result<T, Error> + Send + 'static,
    ) -> Result<Self, Error>
    where
        LiveGroup<P, Q, K>: Send,
    {
        Self::attach(
            controller,
            GroupHandle(live),
            |h| h.0.live(),
            wake,
            move |h| evaluate(&mut h.0),
        )
    }

    /// The host graph's next paced change or retry, on the reactor clock.
    pub fn wake_deadline(&self) -> Option<Timestamp> {
        self.fence.wake_deadline()
    }

    pub fn is_continuous(&self) -> Result<bool, Error> {
        Ok(self.fence.is_continuous()?)
    }

    pub fn evaluate(&mut self) -> Evaluation<T> {
        if !self.fence.is_continuous()? {
            return Err(Error::Unauthorized);
        }
        let update = (self.poll)()?;
        if !self.fence.is_continuous()? {
            return Err(Error::Unauthorized);
        }
        Ok(update)
    }
}

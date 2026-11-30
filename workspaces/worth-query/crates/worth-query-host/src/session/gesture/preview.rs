//! Live observation of a modal gesture's fork that detaches when it settles.
use std::sync::Arc;

use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition,
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    ObservationPolicy, WorthQueryApplicationProjection,
};

use super::OwnedWorkspaceGesture;
use crate::session::owned_session::OwnedRuntime;
use crate::session::{
    QueryBinding, QueryMarker, QueryRow, WorthQueryOwnedSession, WorthQueryPreviewSubscription,
    WorthQueryPreviewSubscriptionDenial, WorthQueryTypedLiveCloseDenial,
    WorthQueryTypedLiveRefreshDenial,
};

/// A `'static` live view of a gesture's fork, from
/// [`OwnedWorkspaceGesture::subscribe_preview`].
///
/// Adopting, cancelling or dropping the gesture on the thread that opened this
/// view releases it, so no close ordering is owed. Afterwards `current`
/// is empty and `refresh` refuses `PreviewClosed`, or `HomeClosed` once the
/// Home has closed. Its native lease is pinned to the opening thread: a
/// gesture adopted on another thread leaves the view to release itself at its
/// next `refresh`, and a gesture cancelled on another thread may refuse until
/// then.
#[must_use]
pub struct OwnedPreviewSubscription<Schema, Intent>
where
    Schema: ApplicationSchema + 'static,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    home: Arc<dyn HomeAttachment>,
    view: WorthQueryPreviewSubscription<'static, Schema, Intent>,
}

/// Whether the Home an owned handle came from is still open.
trait HomeAttachment: Send + Sync {
    fn is_attached(&self) -> bool;
}

impl<Schema, Program> HomeAttachment for OwnedRuntime<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: 'static,
{
    fn is_attached(&self) -> bool {
        self.attached().is_some()
    }
}

impl<Schema, Intent> OwnedPreviewSubscription<Schema, Intent>
where
    Schema: ApplicationSchema + 'static,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    /// The fork's latest observed rows; `None` once the gesture settled, the
    /// Home closed, or a refusal invalidated them.
    pub fn current(&self) -> Option<&[QueryRow<Schema, Intent>]> {
        if self.view.is_released() || !self.home.is_attached() {
            return None;
        }
        self.view.current()
    }

    /// Polls the fork under `session`'s policy and a fresh principal admission.
    pub fn refresh<Program>(
        &mut self,
        session: &WorthQueryOwnedSession<Schema, Program>,
    ) -> Result<Option<&[QueryRow<Schema, Intent>]>, WorthQueryTypedLiveRefreshDenial>
    where
        Program: ApplicationProgramDefinition<Schema> + 'static,
    {
        use WorthQueryTypedLiveRefreshDenial as Denial;
        if !self.home.is_attached() {
            self.view.subscription.take();
            return Err(Denial::HomeClosed);
        }
        if self.view.is_released() {
            self.view.subscription.take();
        }
        session
            .with_session(|session| self.view.refresh(session))
            .unwrap_or(Err(Denial::HomeClosed))
    }

    /// Releases this view early. A view its gesture already released is closed.
    pub fn close(self) -> Result<(), WorthQueryTypedLiveCloseDenial> {
        self.view.close()
    }
}

impl<Schema, Program> OwnedWorkspaceGesture<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    /// Observe a typed query on this gesture's fork. The view never blocks
    /// settling: [`Self::adopt`], [`Self::cancel`] and dropping the gesture
    /// release it.
    pub fn subscribe_preview<Intent>(
        &self,
        intent: Intent,
    ) -> Result<OwnedPreviewSubscription<Schema, Intent>, WorthQueryPreviewSubscriptionDenial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
        self.with_session(|session| {
            let liveness = self
                .preview()
                .bridge_handle_on(session.home.graph_runtime())
                .map_err(WorthQueryPreviewSubscriptionDenial::Preview)?
                .liveness_observer();
            let subscription = session
                .open_owned(intent, ObservationPolicy::default(), Some(&self.previews))
                .map_err(WorthQueryPreviewSubscriptionDenial::Open)?;
            Ok(OwnedPreviewSubscription {
                home: self.custody.clone(),
                view: WorthQueryPreviewSubscription {
                    liveness,
                    branch: self.preview().branch(),
                    subscription: Some(subscription),
                },
            })
        })
    }
}

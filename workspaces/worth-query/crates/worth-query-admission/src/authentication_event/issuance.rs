use std::marker::PhantomData;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use worth_execution::time::TimeSampler;
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaBindingIdentity,
};
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_installation::facade::WorthQueryInstalledApplicationSchema;
use worth_query_installation::facade::{
    WorthQueryClockSourceIdentity, WorthQueryClockTimelineIdentity,
};

use crate::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestInterruption, WorthQueryRequestScope,
};

use super::intent::{
    WorthQueryAuthenticationEventChallenge, WorthQueryAuthenticationEventIntent,
    WorthQueryAuthenticationEventPolicy,
};

mod contract;
mod proof;
mod readmission;
mod retention;
pub use contract::{
    WorthQueryAuthenticationEventDenial, WorthQueryAuthenticationEventFuture,
    WorthQueryAuthenticationEventVerifier, WorthQueryAuthenticationEventVerifierFailure,
};
pub use proof::{WorthQueryAuthenticationEvent, WorthQueryConsumedAuthenticationEvent};
use retention::{AuthenticationEventState, RetainedAuthenticationEvent};

/// One installation-bound owner for challenge issuance, named-clock age,
/// revocation, finite retention and atomic reuse accounting.
pub struct WorthQueryInstalledAuthenticationEventOwner<Schema, Verifier> {
    verifier: Verifier,
    metadata: Arc<WorthQueryAuthenticationEventOwnerMetadata>,
    binding_identity: ApplicationSchemaBindingIdentity,
    owner_identity: Arc<()>,
    source_identity: WorthQueryClockSourceIdentity,
    timeline_identity: WorthQueryClockTimelineIdentity,
    policy: WorthQueryAuthenticationEventPolicy,
    maximum_events: NonZeroUsize,
    state: Mutex<AuthenticationEventState>,
    marker: PhantomData<fn() -> Schema>,
}

mod signing_owner;
pub use signing_owner::{
    WorthQueryAuthenticationEventOwnerMetadata, WorthQueryAuthenticationEventSigningOwner,
};

/// Admission is reserved before external verification. Dropping a cancelled
/// authentication future releases exactly its unfinished reservation.
struct AuthenticationEventReservation<'a> {
    state: &'a Mutex<AuthenticationEventState>,
    identity: u64,
    active: bool,
}

impl Drop for AuthenticationEventReservation<'_> {
    fn drop(&mut self) {
        if self.active {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.pending.remove(&self.identity);
            state.invalidated_pending.remove(&self.identity);
        }
    }
}

pub fn install_authentication_event_owner<Schema, Verifier>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    sampler: Arc<TimeSampler>,
    source_identity: WorthQueryClockSourceIdentity,
    verifier: Verifier,
    policy: WorthQueryAuthenticationEventPolicy,
    maximum_events: NonZeroUsize,
) -> Result<
    WorthQueryInstalledAuthenticationEventOwner<Schema, Verifier>,
    WorthQueryAuthenticationEventDenial,
>
where
    Schema: ApplicationSchema,
    Verifier: WorthQueryAuthenticationEventVerifier,
{
    let verification_configuration = verifier.configuration_identity();
    worth_query_declaration::facade::authentication::WorthQueryAuthenticationVerifierIdentity::validate(verification_configuration)
        .map_err(|_| WorthQueryAuthenticationEventDenial::InvalidInstallation)?;
    let verification_configuration = verification_configuration.to_owned();
    let mut identity = [0_u8; 16];
    getrandom::fill(&mut identity)
        .map_err(|_| WorthQueryAuthenticationEventDenial::EntropyUnavailable)?;
    let timeline_identity = WorthQueryClockTimelineIdentity::declare(format!(
        "authentication-event-{:032x}",
        u128::from_be_bytes(identity),
    ))
    .map_err(|_| WorthQueryAuthenticationEventDenial::InvalidInstallation)?;
    let metadata = Arc::new(WorthQueryAuthenticationEventOwnerMetadata {
        verification_configuration,
        clock_source: source_identity.as_str().to_owned(),
        clock_timeline: timeline_identity.as_str().to_owned(),
    });
    Ok(WorthQueryInstalledAuthenticationEventOwner {
        verifier,
        metadata,
        binding_identity: schema.binding_identity(),
        owner_identity: Arc::new(()),
        source_identity,
        timeline_identity,
        policy,
        maximum_events,
        state: Mutex::new(AuthenticationEventState::new(sampler)),
        marker: PhantomData,
    })
}

impl<Schema, Verifier> WorthQueryInstalledAuthenticationEventOwner<Schema, Verifier>
where
    Verifier: WorthQueryAuthenticationEventVerifier,
{
    pub fn signing_owner(self: &Arc<Self>) -> WorthQueryAuthenticationEventSigningOwner<Schema>
    where
        Schema: 'static,
        Verifier: Send + Sync + 'static,
    {
        let owner = Arc::clone(self);
        let readmission_owner = Arc::clone(self);
        WorthQueryAuthenticationEventSigningOwner {
            owner_identity: Arc::clone(&self.owner_identity),
            metadata: Arc::clone(&self.metadata),
            binding_identity: self.binding_identity.clone(),
            consume: Arc::new(move |event, principal, intent, scope| {
                owner.consume_for_signing(event, principal, intent, scope)
            }),
            readmit: Arc::new(move |consumed| readmission_owner.readmit_for_publication(consumed)),
        }
    }

    pub async fn authenticate(
        &self,
        credential: Verifier::Credential,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        intent: WorthQueryAuthenticationEventIntent,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryAuthenticationEvent<Schema>, WorthQueryAuthenticationEventDenial> {
        if !principal.clock().same_clock(scope.clock()) {
            return Err(WorthQueryAuthenticationEventDenial::ClockIdentityChanged);
        }
        self.check_principal(principal)?;
        check_interruption(scope)?;
        let mut reservation = self.reserve_challenge(principal.identity())?;
        let event_id = reservation.identity;
        let mut nonce = [0_u8; 32];
        getrandom::fill(&mut nonce)
            .map_err(|_| WorthQueryAuthenticationEventDenial::EntropyUnavailable)?;
        let challenge = WorthQueryAuthenticationEventChallenge::issued(
            nonce,
            principal.identity().clone(),
            intent.clone(),
        );
        self.verifier
            .verify(credential, &challenge, scope)
            .await
            .map_err(WorthQueryAuthenticationEventDenial::VerifierFailed)?;
        check_interruption(scope)?;
        if !principal.clock().same_clock(scope.clock()) {
            return Err(WorthQueryAuthenticationEventDenial::ClockIdentityChanged);
        }
        self.check_principal(principal)?;
        let mut state = self.state();
        if state.invalidated_pending.contains(&event_id) {
            return Err(WorthQueryAuthenticationEventDenial::EventRevoked);
        }
        let now = state.observe_time()?;
        let expires_at = now
            .checked_add(self.policy.maximum_age_nanoseconds())
            .ok_or(WorthQueryAuthenticationEventDenial::ClockRangeExceeded)?;
        let revoked = Arc::new(AtomicBool::new(false));
        state.events.insert(
            event_id,
            RetainedAuthenticationEvent {
                principal: principal.identity().clone(),
                expires_at_nanoseconds: expires_at,
                remaining_uses: self.policy.reuse().maximum_uses(),
                revoked: Arc::clone(&revoked),
            },
        );
        state.expiry_order.insert((expires_at, event_id));
        state.pending.remove(&event_id);
        state.invalidated_pending.remove(&event_id);
        reservation.active = false;
        Ok(WorthQueryAuthenticationEvent {
            owner_identity: Arc::clone(&self.owner_identity),
            event_id,
            event_reference: nonce,
            verification_configuration: self.metadata.verification_configuration.clone(),
            binding_identity: self.binding_identity.clone(),
            principal: principal.identity().clone(),
            intent,
            policy: self.policy,
            source_identity: self.source_identity.clone(),
            timeline_identity: self.timeline_identity.clone(),
            issued_at_nanoseconds: now,
            expires_at_nanoseconds: expires_at,
            revoked,
            marker: PhantomData,
        })
    }

    pub fn consume_for_signing(
        &self,
        event: &WorthQueryAuthenticationEvent<Schema>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        expected_intent: &WorthQueryAuthenticationEventIntent,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryConsumedAuthenticationEvent<Schema>, WorthQueryAuthenticationEventDenial>
    {
        self.check_event(event)?;
        if !principal.clock().same_clock(scope.clock()) {
            return Err(WorthQueryAuthenticationEventDenial::ClockIdentityChanged);
        }
        self.check_principal(principal)?;
        check_interruption(scope)?;
        if event.principal != *principal.identity() {
            return Err(WorthQueryAuthenticationEventDenial::PrincipalMismatch);
        }
        if event.intent != *expected_intent {
            return Err(WorthQueryAuthenticationEventDenial::IntentMismatch);
        }
        if event.revoked.load(Ordering::Acquire) {
            return Err(WorthQueryAuthenticationEventDenial::EventRevoked);
        }
        let mut state = self.state();
        let now = state.observe_time()?;
        if now >= event.expires_at_nanoseconds {
            state.remove_event(event.event_id);
            return Err(WorthQueryAuthenticationEventDenial::EventExpired);
        }
        state.discard_expired(now);
        let retained = state
            .events
            .get_mut(&event.event_id)
            .ok_or(WorthQueryAuthenticationEventDenial::EventUnavailable)?;
        if retained.revoked.load(Ordering::Acquire) {
            return Err(WorthQueryAuthenticationEventDenial::EventRevoked);
        }
        retained.remaining_uses -= 1;
        if retained.remaining_uses == 0 {
            state.remove_event(event.event_id);
        }
        Ok(WorthQueryConsumedAuthenticationEvent {
            owner_identity: Arc::clone(&self.owner_identity),
            binding_identity: self.binding_identity.clone(),
            event_reference: event.event_reference,
            verification_configuration: event.verification_configuration.clone(),
            principal: event.principal.clone(),
            intent: event.intent.clone(),
            source_identity: event.source_identity.clone(),
            timeline_identity: event.timeline_identity.clone(),
            policy: event.policy,
            issued_at_nanoseconds: event.issued_at_nanoseconds,
            expires_at_nanoseconds: event.expires_at_nanoseconds,
            observed_at_nanoseconds: now,
            principal_valid_until: principal.valid_until(),
            principal_clock: principal.clock().clone(),
            revoked: Arc::clone(&event.revoked),
            marker: PhantomData,
        })
    }

    pub const fn policy(&self) -> WorthQueryAuthenticationEventPolicy {
        self.policy
    }

    fn check_event(
        &self,
        event: &WorthQueryAuthenticationEvent<Schema>,
    ) -> Result<(), WorthQueryAuthenticationEventDenial> {
        if !Arc::ptr_eq(&self.owner_identity, &event.owner_identity) {
            return Err(WorthQueryAuthenticationEventDenial::WrongOwner);
        }
        if self.binding_identity != event.binding_identity {
            return Err(WorthQueryAuthenticationEventDenial::WrongSchemaBinding);
        }
        Ok(())
    }

    fn check_principal(
        &self,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    ) -> Result<(), WorthQueryAuthenticationEventDenial> {
        if self.binding_identity != *principal.binding_identity() {
            return Err(WorthQueryAuthenticationEventDenial::WrongSchemaBinding);
        }
        if principal.is_expired() {
            return Err(WorthQueryAuthenticationEventDenial::PrincipalExpired);
        }
        Ok(())
    }

    fn state(&self) -> std::sync::MutexGuard<'_, AuthenticationEventState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn reserve_challenge(
        &self,
        principal: &WorthQueryExternalPrincipalIdentity,
    ) -> Result<AuthenticationEventReservation<'_>, WorthQueryAuthenticationEventDenial> {
        let mut state = self.state();
        let now = state.observe_time()?;
        state.discard_expired(now);
        if state.events.len() + state.pending.len() >= self.maximum_events.get() {
            return Err(WorthQueryAuthenticationEventDenial::CapacityExceeded);
        }
        let identity = state.next_identity()?;
        state.pending.insert(identity, principal.clone());
        Ok(AuthenticationEventReservation {
            state: &self.state,
            identity,
            active: true,
        })
    }
}

fn check_interruption(
    scope: &WorthQueryRequestScope,
) -> Result<(), WorthQueryAuthenticationEventDenial> {
    match scope.interruption() {
        None => Ok(()),
        Some(WorthQueryRequestInterruption::Cancelled) => {
            Err(WorthQueryAuthenticationEventDenial::Cancelled)
        }
        Some(WorthQueryRequestInterruption::DeadlineExceeded) => {
            Err(WorthQueryAuthenticationEventDenial::DeadlineExceeded)
        }
    }
}

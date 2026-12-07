//! Sealed placement carried through the actual Host/Store opening recipe.
//!
//! Only `certification-test-authority` builds can arm an observer or carry an
//! opening control. Every other build keeps the opening recipe's observation
//! points as zero-sized no-ops and exposes an uninhabited control type, so no
//! production binary can reach a test door into Home opening.
use std::sync::Arc;
#[cfg(feature = "certification-test-authority")]
use std::sync::{Mutex, Weak};
#[cfg(feature = "certification-test-authority")]
use worth_store::physical_runtime::{FilesystemMediaAdmission, PhysicalRecoveryProcessYieldpoint};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationHomeOpeningStage {
    DescriptorIncarnation,
    NativeReadmission,
    WorldReconciliation,
    QueryReadmission,
    Custody,
    ServiceHandoff,
}
impl ApplicationHomeOpeningStage {
    pub const ALL: [Self; 6] = [
        Self::DescriptorIncarnation,
        Self::NativeReadmission,
        Self::WorldReconciliation,
        Self::QueryReadmission,
        Self::Custody,
        Self::ServiceHandoff,
    ];
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationHomeOpeningEdge {
    Before,
    After,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApplicationHomeOpeningArrival {
    pub stage: ApplicationHomeOpeningStage,
    pub edge: ApplicationHomeOpeningEdge,
}

/// Purely observational durable transition state reported by Store on open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationHomeTransitionOpeningObservation {
    Current,
    Fresh,
    UnopenedStep { step: u32 },
    RecoveredOpenWithoutNative { step: u32 },
    RecoveredWithNative { step: u32 },
    StepsDurableBindingPending,
}

/// An inert observation can be defaulted; an armed observer is minted only by
/// the Store certification constructor below. It returns no proof or authority.
#[derive(Clone, Default)]
pub struct ApplicationHomeOpeningObservation {
    #[cfg(feature = "certification-test-authority")]
    observer: Option<Arc<dyn Fn(ApplicationHomeOpeningArrival) + Send + Sync>>,
    #[cfg(feature = "certification-test-authority")]
    transition_observer:
        Option<Arc<dyn Fn(ApplicationHomeTransitionOpeningObservation) + Send + Sync>>,
    #[cfg(feature = "certification-test-authority")]
    physical: Option<Arc<Mutex<Weak<worth_store::physical_runtime::ServingPhysicalRuntime>>>>,
}
impl ApplicationHomeOpeningObservation {
    pub(crate) fn bind_physical(
        &self,
        serving: &Arc<worth_store::physical_runtime::ServingPhysicalRuntime>,
    ) {
        #[cfg(feature = "certification-test-authority")]
        if let Some(slot) = &self.physical {
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(serving);
        }
        #[cfg(not(feature = "certification-test-authority"))]
        let _ = serving;
    }
    pub fn arrive_for_test(
        &self,
        stage: ApplicationHomeOpeningStage,
        edge: ApplicationHomeOpeningEdge,
    ) {
        #[cfg(feature = "certification-test-authority")]
        if let Some(observer) = &self.observer {
            observer(ApplicationHomeOpeningArrival { stage, edge });
        }
        #[cfg(not(feature = "certification-test-authority"))]
        let _ = (stage, edge);
    }
    pub(crate) fn observe_transition_for_test(
        &self,
        state: ApplicationHomeTransitionOpeningObservation,
    ) {
        #[cfg(feature = "certification-test-authority")]
        if let Some(observer) = &self.transition_observer {
            observer(state);
        }
        #[cfg(not(feature = "certification-test-authority"))]
        let _ = state;
    }
}

/// No public ordinary constructor, clone, Default, or deserializer.
#[cfg(feature = "certification-test-authority")]
pub struct ApplicationHomeOpeningControlForTest {
    observation: ApplicationHomeOpeningObservation,
    media: Option<FilesystemMediaAdmission>,
    recovery: Option<PhysicalRecoveryProcessYieldpoint>,
}

/// An ordinary build has no opening control: the type is uninhabited, so the
/// Host's optional control is always absent and the door below is dead code.
///
/// ```compile_fail,E0599
/// use worth_store_application::ApplicationHomeOpeningControlForTest;
/// let _control = ApplicationHomeOpeningControlForTest::new_for_test(|_| {});
/// ```
///
/// Nor can an ordinary build reach the receiver's physical scheduling control:
///
/// ```compile_fail,E0432
/// use worth_store_application::ApplicationHomePhysicalControlForTest;
/// ```
#[cfg(not(feature = "certification-test-authority"))]
pub enum ApplicationHomeOpeningControlForTest {}

#[cfg(feature = "certification-test-authority")]
impl ApplicationHomeOpeningControlForTest {
    pub fn new_for_test(
        observer: impl Fn(ApplicationHomeOpeningArrival) + Send + Sync + 'static,
    ) -> Self {
        Self {
            observation: ApplicationHomeOpeningObservation {
                observer: Some(Arc::new(observer)),
                transition_observer: None,
                physical: Some(Arc::new(Mutex::new(Weak::new()))),
            },
            media: None,
            recovery: None,
        }
    }
    pub fn with_transition_observer_for_test(
        mut self,
        observer: impl Fn(ApplicationHomeTransitionOpeningObservation) + Send + Sync + 'static,
    ) -> Self {
        self.observation.transition_observer = Some(Arc::new(observer));
        self
    }
    pub fn with_media_for_test(mut self, media: FilesystemMediaAdmission) -> Self {
        self.media = Some(media);
        self
    }
    pub fn with_recovery_yieldpoint_for_test(
        mut self,
        recovery: PhysicalRecoveryProcessYieldpoint,
    ) -> Self {
        self.recovery = Some(recovery);
        self
    }
    pub fn physical_control_for_test(&self) -> ApplicationHomePhysicalControlForTest {
        ApplicationHomePhysicalControlForTest {
            serving: self
                .observation
                .physical
                .as_ref()
                .expect("certification constructor owns its scheduler slot")
                .clone(),
        }
    }
    pub fn observation(&self) -> ApplicationHomeOpeningObservation {
        self.observation.clone()
    }
}

#[cfg(not(feature = "certification-test-authority"))]
impl ApplicationHomeOpeningControlForTest {
    pub fn observation(&self) -> ApplicationHomeOpeningObservation {
        match *self {}
    }
}

#[cfg(feature = "certification-test-authority")]
impl crate::ApplicationHomeRequest {
    /// Transfers only placement into this same production request.
    pub fn with_opening_control_for_test(
        mut self,
        control: ApplicationHomeOpeningControlForTest,
    ) -> Self {
        self.opening_observation = control.observation;
        let mut opening = crate::open::physical_admission::PhysicalOpening::production();
        if let Some(media) = control.media {
            opening = opening.with_media(media);
        }
        if let Some(recovery) = control.recovery {
            opening = opening.with_recovery_yieldpoint(recovery);
        }
        self.controls.opening = Some(opening);
        self
    }
}

#[cfg(not(feature = "certification-test-authority"))]
impl crate::ApplicationHomeRequest {
    /// The control is uninhabited in an ordinary Store build, so this door
    /// cannot be entered.
    pub fn with_opening_control_for_test(
        self,
        control: ApplicationHomeOpeningControlForTest,
    ) -> Self {
        match control {}
    }
}

/// Scheduling only, weakly attached to this exact actual Store receiver.
#[cfg(feature = "certification-test-authority")]
pub struct ApplicationHomePhysicalControlForTest {
    serving: Arc<Mutex<Weak<worth_store::physical_runtime::ServingPhysicalRuntime>>>,
}
#[cfg(feature = "certification-test-authority")]
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ApplicationHomePhysicalControlDenial {
    Unavailable,
    Poisoned,
}
#[cfg(feature = "certification-test-authority")]
impl ApplicationHomePhysicalControlForTest {
    pub fn pause_mutation_for_test(
        &self,
        seam: worth_store::physical_runtime::certification::CertificationPhysicalMutationCheckpoint,
    ) -> Result<
        worth_store::physical_runtime::certification::CertificationPhysicalMutationPauseGate,
        ApplicationHomePhysicalControlDenial,
    > {
        let serving = self
            .serving
            .lock()
            .map_err(|_| ApplicationHomePhysicalControlDenial::Poisoned)?
            .upgrade()
            .ok_or(ApplicationHomePhysicalControlDenial::Unavailable)?;
        Ok(serving.certification_pause_physical_mutation_at(seam))
    }
}

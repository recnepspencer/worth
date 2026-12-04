//! Admit one real required successor from the existing Fresh disclosure.
//!
//! The disclosure stays intact for Schedule -> Execute. A paid shallow source
//! copy moves to the registry's retained readmission owner. This child is
//! registered only with the selected execution continuation.

use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

use worth_query_installation::facade::ApplicationSchema;

use super::super::disclosure::ValidatedOutputDisclosure;
use super::super::PreparedRequiredFreshSlot;

use super::*;

mod admission_court;

mod coordination;

//! Blob transfer: resumable staged uploads held in the uploader's custody
//! and counted by the admission gate, and ranged downloads that ask the
//! row and field disclosure before they read a byte or a length.

mod range;
mod upload;

pub(crate) use range::{download, Opener};
pub(crate) use upload::{Staged, UploadTable};

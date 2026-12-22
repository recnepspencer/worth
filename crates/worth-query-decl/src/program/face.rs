//! The public face of a program that keeps declarations to its crate. A
//! list is as public as its program, so a public one cannot list a type
//! only its crate names. The crate declares the whole program privately
//! and publishes a face of it, listing what others may use.

use std::marker::PhantomData;

/// `Self` is the public face of a program: it installs that program's
/// parts and lists some of them. `worth_program!` implements it for
/// `face_of: Whole` as `FaceOf<Behind<Whole>>`. Only the crate declaring
/// the face can, since [`Behind`] belongs to no other, so no crate makes
/// another's program front one of its own.
// v2-guard: law-trait
pub trait FaceOf<Q> {}

/// The program `Q` behind a public [face](FaceOf).
pub struct Behind<Q>(PhantomData<fn() -> Q>);

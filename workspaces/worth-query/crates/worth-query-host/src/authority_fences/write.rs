//! Fragment membership of a writing view.
//!
//! A view's fragment admits its own entities, aspects and relations.
//!
//! ```no_run
//! use worth_query_host::facade::{
//!     declaration::application_schema::fragment::{Entity, Fragment, NoBindings, Relation},
//!     primary_graph::{CandidateEntity, FragmentDenial, View, Writing},
//! };
//! struct Sheet;
//! impl Entity for Sheet {
//!     const NAME: &'static str = "sheet";
//!     type Aspects = ();
//!     type Relations = (Overlays,);
//! }
//! struct Overlays;
//! impl Relation for Overlays {
//!     const NAME: &'static str = "overlays";
//!     type To = Sheet;
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     const NAME: &'static str = "drawings";
//!     type Bindings = NoBindings;
//!     type Members = (Sheet,);
//! }
//! fn retire(
//!     view: &mut View<'_, Drawings, Writing<'_>>,
//!     sheet: &CandidateEntity<Sheet>,
//! ) -> Result<(), FragmentDenial> {
//!     view.unlink(sheet, Overlays, sheet)?;
//!     view.delete(sheet)
//! }
//! ```
//!
//! Another fragment's entity cannot be deleted through it.
//!
//! ```compile_fail,E0277
//! use worth_query_host::facade::{
//!     declaration::application_schema::fragment::{Entity, Fragment, NoBindings},
//!     primary_graph::{CandidateEntity, FragmentDenial, View, Writing},
//! };
//! struct Sheet;
//! impl Entity for Sheet {
//!     const NAME: &'static str = "sheet";
//!     type Aspects = ();
//!     type Relations = ();
//! }
//! struct Ledger;
//! impl Entity for Ledger {
//!     const NAME: &'static str = "ledger";
//!     type Aspects = ();
//!     type Relations = ();
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     const NAME: &'static str = "drawings";
//!     type Bindings = NoBindings;
//!     type Members = (Sheet,);
//! }
//! fn retire(
//!     view: &mut View<'_, Drawings, Writing<'_>>,
//!     ledger: &CandidateEntity<Ledger>,
//! ) -> Result<(), FragmentDenial> {
//!     view.delete(ledger)
//! }
//! ```
//!
//! A relation its fragment does not declare cannot be unlinked through it.
//!
//! ```compile_fail,E0277
//! use worth_query_host::facade::{
//!     declaration::application_schema::fragment::{Entity, Fragment, NoBindings, Relation},
//!     primary_graph::{CandidateEntity, FragmentDenial, View, Writing},
//! };
//! struct Sheet;
//! impl Entity for Sheet {
//!     const NAME: &'static str = "sheet";
//!     type Aspects = ();
//!     type Relations = ();
//! }
//! struct Overlays;
//! impl Relation for Overlays {
//!     const NAME: &'static str = "overlays";
//!     type To = Sheet;
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     const NAME: &'static str = "drawings";
//!     type Bindings = NoBindings;
//!     type Members = (Sheet,);
//! }
//! fn detach(
//!     view: &mut View<'_, Drawings, Writing<'_>>,
//!     sheet: &CandidateEntity<Sheet>,
//! ) -> Result<(), FragmentDenial> {
//!     view.unlink(sheet, Overlays, sheet)
//! }
//! ```

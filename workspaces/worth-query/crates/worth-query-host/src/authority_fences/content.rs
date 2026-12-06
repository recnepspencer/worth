//! Content attachment through a writing view.
//!
//! A view attaches content to a column of its own fragment's aspect and
//! returns the reference that column stores.
//!
//! ```no_run
//! use worth_foundational::facade::ContentRefId;
//! use worth_query_host::facade::CanonicalDigestId;
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::{CandidateEntity, FragmentDenial, View, Writing},
//! };
//! #[derive(Clone, Copy)]
//! struct Grid;
//! impl ApplicationContentBinding for Grid {
//!     type Value = Vec<u8>;
//!     const IDENTITY: CanonicalDigestId = CanonicalDigestId::new([1; 32]);
//!     const NAME: &'static str = "grid";
//!     const VERSION: u32 = 1;
//!     const MAXIMUM_FRAME_BYTES: usize = 64;
//!     fn payload_length(
//!         value: &Vec<u8>,
//!         _: &mut dyn ApplicationContentControl,
//!     ) -> Result<usize, ApplicationContentCodecDenial> {
//!         Ok(value.len())
//!     }
//!     fn encode(
//!         value: &Vec<u8>,
//!         out: &mut dyn ApplicationContentEncoder,
//!     ) -> Result<(), ApplicationContentCodecDenial> {
//!         out.append(value)
//!     }
//!     fn validate(
//!         _: &[u8],
//!         _: &mut dyn ApplicationContentControl,
//!     ) -> Result<(), ApplicationContentCodecDenial> {
//!         Ok(())
//!     }
//!     fn verify_encoding(
//!         _: &Vec<u8>,
//!         _: &[u8],
//!         _: &mut dyn ApplicationContentControl,
//!     ) -> Result<(), ApplicationContentCodecDenial> {
//!         Ok(())
//!     }
//! }
//! struct Bindings;
//! impl BindingSet for Bindings {
//!     type Work<'a> = ValueDecodeAdmission<'a>;
//!     fn with_admission<T>(
//!         work: &mut Self::Work<'_>,
//!         run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
//!     ) -> T {
//!         run(work)
//!     }
//! }
//! impl Scalar<ContentRefId> for Bindings {
//!     type Binding = ContentRefApplicationValueBinding;
//! }
//! struct Plot(ContentRefId);
//! impl Record<Plot> for Bindings {
//!     fn record() -> impl Shape<Plot, Self> {
//!         field("grid", |row: &Plot| row.0).build(|grid, _: &mut ValueDecodeAdmission<'_>| {
//!             Ok::<_, std::convert::Infallible>(Plot(grid))
//!         })
//!     }
//! }
//! struct Samples;
//! impl Aspect for Samples {
//!     const NAME: &'static str = "samples";
//!     type Row = Plot;
//! }
//! struct Sheet;
//! impl Entity for Sheet {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "sheet";
//!     type Aspects = (Samples,);
//!     type Relations = ();
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = Bindings;
//!     type Members = (Sheet,);
//! }
//! struct Ledgers;
//! impl Fragment for Ledgers {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "ledgers";
//!     type Bindings = Bindings;
//!     type Members = (Sheet,);
//! }
//! fn attach(
//!     view: &mut View<'_, Drawings, Writing<'_>>,
//!     sheet: &CandidateEntity<Sheet>,
//! ) -> Result<ContentRefId, FragmentDenial> {
//!     let grid = content_field(record_field(Drawings, Sheet, Samples, "grid"), Grid);
//!     view.attach_content(sheet, grid, &vec![1, 2, 3])
//! }
//! ```
//!
//! The same column selected through another fragment cannot be attached
//! through this view.
//!
//! ```compile_fail
//! use worth_foundational::facade::ContentRefId;
//! use worth_query_host::facade::CanonicalDigestId;
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::{CandidateEntity, FragmentDenial, View, Writing},
//! };
//! #[derive(Clone, Copy)]
//! struct Grid;
//! impl ApplicationContentBinding for Grid {
//!     type Value = Vec<u8>;
//!     const IDENTITY: CanonicalDigestId = CanonicalDigestId::new([1; 32]);
//!     const NAME: &'static str = "grid";
//!     const VERSION: u32 = 1;
//!     const MAXIMUM_FRAME_BYTES: usize = 64;
//!     fn payload_length(
//!         value: &Vec<u8>,
//!         _: &mut dyn ApplicationContentControl,
//!     ) -> Result<usize, ApplicationContentCodecDenial> {
//!         Ok(value.len())
//!     }
//!     fn encode(
//!         value: &Vec<u8>,
//!         out: &mut dyn ApplicationContentEncoder,
//!     ) -> Result<(), ApplicationContentCodecDenial> {
//!         out.append(value)
//!     }
//!     fn validate(
//!         _: &[u8],
//!         _: &mut dyn ApplicationContentControl,
//!     ) -> Result<(), ApplicationContentCodecDenial> {
//!         Ok(())
//!     }
//!     fn verify_encoding(
//!         _: &Vec<u8>,
//!         _: &[u8],
//!         _: &mut dyn ApplicationContentControl,
//!     ) -> Result<(), ApplicationContentCodecDenial> {
//!         Ok(())
//!     }
//! }
//! struct Bindings;
//! impl BindingSet for Bindings {
//!     type Work<'a> = ValueDecodeAdmission<'a>;
//!     fn with_admission<T>(
//!         work: &mut Self::Work<'_>,
//!         run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
//!     ) -> T {
//!         run(work)
//!     }
//! }
//! impl Scalar<ContentRefId> for Bindings {
//!     type Binding = ContentRefApplicationValueBinding;
//! }
//! struct Plot(ContentRefId);
//! impl Record<Plot> for Bindings {
//!     fn record() -> impl Shape<Plot, Self> {
//!         field("grid", |row: &Plot| row.0).build(|grid, _: &mut ValueDecodeAdmission<'_>| {
//!             Ok::<_, std::convert::Infallible>(Plot(grid))
//!         })
//!     }
//! }
//! struct Samples;
//! impl Aspect for Samples {
//!     const NAME: &'static str = "samples";
//!     type Row = Plot;
//! }
//! struct Sheet;
//! impl Entity for Sheet {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "sheet";
//!     type Aspects = (Samples,);
//!     type Relations = ();
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = Bindings;
//!     type Members = (Sheet,);
//! }
//! struct Ledgers;
//! impl Fragment for Ledgers {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "ledgers";
//!     type Bindings = Bindings;
//!     type Members = (Sheet,);
//! }
//! fn attach(
//!     view: &mut View<'_, Drawings, Writing<'_>>,
//!     sheet: &CandidateEntity<Sheet>,
//! ) -> Result<ContentRefId, FragmentDenial> {
//!     let grid = content_field(record_field(Ledgers, Sheet, Samples, "grid"), Grid);
//!     view.attach_content(sheet, grid, &vec![1, 2, 3])
//! }
//! ```

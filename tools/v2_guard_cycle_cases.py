"""The v2_guard self-test cases for the intra-package module DAG rule.

`tools/v2_guard_selftest.py` plants each case in its scratch copy: every case
must be reported.
"""

# Intra-package module DAG: worth-id and worth-store are acyclic.
CYCLE = 'module cycle'
CYCLE_CASES = [
 ("mounted read module back edge",
  [('crates/worth-query-host/src/memo/answers/mod.rs', 'mod answer;',
    'mod answer;\nuse crate::session::Session;')],
  None, None, 'read -> session (memo/answers/mod.rs:'),
 ("module 2-cycle", [('crates/worth-id/src/entity.rs', '\nuse crate::{derive,', '\nuse crate::names::PackageName;\nuse crate::{derive,'),
                     ('crates/worth-id/src/names.rs', '\nuse std::fmt;', '\nuse std::fmt;\nuse crate::entity::TableId;')],
  None, None, 'crates/worth-id/src: module cycle entity -> names -> entity (entity.rs:'),
 ("module 3-cycle", [('crates/worth-id/src/band.rs', '\n\n', '\n\nuse crate::{names::{BranchId, HomeId}, Error};\n'),
                     ('crates/worth-id/src/width.rs', '\n\n', '\n\nuse crate::band::package_in_band;\n')],
  None, None, 'crates/worth-id/src: module cycle band -> names -> width -> band'),
 ("module super back edge", [('crates/worth-store/src/wal/frame.rs', '\nuse crate::Error;', '\nuse crate::Error;\nuse crate::blob::BlobId;'),
                             ('crates/worth-store/src/blob/gc.rs', '\nuse std::collections::BTreeSet;',
                              '\nuse std::collections::BTreeSet;\nuse super::super::wal::Frame;')],
  None, None, 'crates/worth-store/src: module cycle blob -> wal -> blob (blob/gc.rs:'),
]
# A path through a crate-root re-export is an edge to the module that owns
# the name: ledger -> kernel is real, so kernel naming a ledger item through
# the root closes a cycle whichever form the root binds it in.
EXEC_LIB, EXEC_KERNEL = 'crates/worth-exec/src/lib.rs', 'crates/worth-exec/src/kernel/mod.rs'
LEDGER_EXPORT = 'pub use ledger::{ChargedBytes, WorkLedger};'
KERNEL_CYCLE = 'crates/worth-exec/src: module cycle kernel -> ledger -> kernel (kernel/mod.rs:'
CYCLE_CASES += [
 ("re-export cycle", [(EXEC_LIB, LEDGER_EXPORT, LEDGER_EXPORT + '\npub(crate) use ledger::Spend;'),
                      (EXEC_KERNEL, '\nmod ceiling;', '\nmod ceiling;\nuse crate::Spend;')],
  None, None, KERNEL_CYCLE),
 ("renamed grouped re-export cycle", [(EXEC_LIB, LEDGER_EXPORT, 'pub use ledger::{ChargedBytes, WorkLedger as Ledger, spend::Span};'),
                                      (EXEC_KERNEL, '\nmod ceiling;', '\nmod ceiling;\nfn span() -> crate::Span { todo!() }')],
  None, None, KERNEL_CYCLE),
 ("glob re-export cycle", [(EXEC_LIB, LEDGER_EXPORT, 'use ledger::*;'),
                           (EXEC_KERNEL, '\nmod ceiling;', '\nmod ceiling;\nuse crate::{Error, WorkLedger};')],
  None, None, KERNEL_CYCLE),
 ("super re-export cycle", EXEC_KERNEL, '\nmod ceiling;', '\nmod ceiling;\nuse super::ChargedBytes;', KERNEL_CYCLE),
 ("error module path not exempt", 'crates/worth-id/src/names.rs', '\nuse std::fmt;',
  '\nuse std::fmt;\nuse crate::error::Error;', 'crates/worth-id/src: module cycle'),
 ("error re-exported from another module not exempt",
  [('crates/worth-id/src/lib.rs', 'pub use error::Error;', 'pub use stamp::Error;'),
   ('crates/worth-id/src/names.rs', '\nuse std::fmt;', '\nuse std::fmt;\nuse crate::Error;')],
  None, None, 'crates/worth-id/src: module cycle names -> stamp -> names (names.rs:'),
 ("stale error exemption", 'crates/worth-id/src/error.rs', 'use crate::{HomeId, HomeIncarnation};', '',
  'crates/worth-id/src: `error` is a leaf module; drop the package from ERROR_EDGE_EXEMPT'),
]

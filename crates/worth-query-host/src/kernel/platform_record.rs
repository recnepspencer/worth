//! Admission uses the installed layout and both identities in the host grant.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn admit_platform_record_write(
        installed_as_platform: bool, grant_home: u128, current_home: u128,
        grant_table: u32, write_table: u32,
    ) -> (allowed: bool);
    ensures {
        allowed <==> installed_as_platform && grant_home == current_home && grant_table == write_table,
    }
    body {
        installed_as_platform
            && grant_home == current_home
            && grant_table == write_table
    }
}

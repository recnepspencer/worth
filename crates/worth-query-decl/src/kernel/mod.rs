//! Producer dependency order and reference admission shared by assembly and writes.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

verus_fn! {
    /// Stored emissions and their fixed projections inherit the writer's
    /// rank. Computed values still depend on a complete formula group.
    pub(crate) fn ranked_supplier(emitted: bool, derived_input: bool) -> (ranked: bool);
    ensures {
        ranked <==> emitted && !derived_input,
    }
    body {
        emitted && !derived_input
    }
}

verus_fn! {
    /// A ranked writer sees its own prior emissions. Other readers must
    /// wait for current inputs, even beside an earlier observation.
    pub(crate) fn earlier_only(
        field: bool, probe: bool, output: bool, current: bool, own: bool, ranked_supplier: bool,
    ) -> (prefix: bool);
    ensures {
        prefix <==> ranked_supplier && (own || (!current && (field || probe || output))),
    }
    body {
        ranked_supplier && (own || (field || probe || output) && !current)
    }
}

verus_items! {
    pub(crate) enum WeakInput {
        Unused,
        Guard,
        Opaque,
    }

    /// Which transaction read must succeed for this endpoint. Home records
    /// are held once per referencing row, independent of branch visibility.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum ReferenceCheck {
        None,
        Branch,
        Home,
    }
}

verus_fn! {
    /// Required callbacks receive both declared inputs and implicit group keys.
    /// A codec hiding endpoints cannot satisfy the draft's visibility check.
    pub(crate) fn weak_input(weak: bool, field: bool, group_key: bool, scalar: bool) -> (rule: WeakInput);
    ensures {
        rule == WeakInput::Unused <==> !weak || (!field && !group_key),
        rule == WeakInput::Guard <==> weak && (field || group_key) && scalar,
        rule == WeakInput::Opaque <==> weak && (field || group_key) && !scalar,
    }
    body {
        if !weak || !(field || group_key) {
            WeakInput::Unused
        } else if scalar {
            WeakInput::Guard
        } else {
            WeakInput::Opaque
        }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    // Interpret the selected obligation for arbitrary transaction results.
    // A Home hold can be retained from the prior image or established now.
    spec fn satisfied(
        check: ReferenceCheck, branch_visible: bool, home_record_exists: bool,
    ) -> bool {
        match check {
            ReferenceCheck::None => true,
            ReferenceCheck::Branch => branch_visible,
            ReferenceCheck::Home => home_record_exists,
        }
    }
}

verus_fn! {
    /// A link requires authority over both endpoints of an edit. An old
    /// weak target can have disappeared, so only check a submitted target.
    pub(crate) fn reference_check(
        home: bool, link: bool, guarded: bool, written: bool, after: bool,
    ) -> (check: ReferenceCheck);
    ensures {
        forall |visible: bool, exists: bool| #[trigger] satisfied(check, visible, exists) ==
            if home { exists } else { !written || !(link || (guarded && after)) || visible },
        check == ReferenceCheck::Home <==> home,
        check == ReferenceCheck::Branch <==> !home && written && (link || (guarded && after)),
        check == ReferenceCheck::None <==> !home && (!written || (!link && (!guarded || !after))),
    }
    body {
        if home {
            ReferenceCheck::Home
        } else if written && (link || (after && guarded)) {
            ReferenceCheck::Branch
        } else {
            ReferenceCheck::None
        }
    }
}

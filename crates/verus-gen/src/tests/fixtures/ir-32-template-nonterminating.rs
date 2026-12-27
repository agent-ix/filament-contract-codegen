// SPDX-License-Identifier: AGPL-3.0-or-later
// A recursive helper that does not decrease must not verify (FR-350, TC-267).

pub mod store {
    use vstd::prelude::*;

    verus! {
        pub open spec fn non_terminating_recursion(n: nat) -> nat
            decreases n
        {
            if n == 0 { 0 } else { non_terminating_recursion(n) }
        }
    }
}

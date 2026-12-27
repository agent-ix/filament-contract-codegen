// SPDX-License-Identifier: AGPL-3.0-or-later
// Standalone templates for FR-350 and TC-267. Verus checks this file without Cargo.

pub mod store {
    use vstd::prelude::*;

    verus! {
        pub struct Counter {
            pub value: u64,
        }

        pub open spec fn recursive_count(n: nat) -> nat
            decreases n
        {
            if n == 0 { 0 } else { 1 + recursive_count((n - 1) as nat) }
        }

        pub proof fn recursive_count_is_n(n: nat)
            ensures recursive_count(n) == n
            decreases n
        {
            reveal(recursive_count);
            if n > 0 {
                recursive_count_is_n((n - 1) as nat);
            }
        }

        pub fn count_down(n: u64) -> (result: u64)
            requires n <= 1000
            ensures result == 0
        {
            let mut i = n;
            while i > 0
                invariant
                    i <= n,
                decreases i,
            {
                i = i - 1;
            }
            i
        }

        pub fn bounded_add(left: i64, right: i64) -> (result: i64)
            requires i64::MIN as int <= left as int + right as int,
                left as int + right as int <= i64::MAX as int,
            ensures result as int == left as int + right as int
        {
            left + right
        }

        impl Counter {
            pub fn ordinary_getter(&self) -> (result: u64)
                ensures result == self.value
            {
                self.value
            }

            pub fn mutable_postcondition(&mut self)
                requires self.value < 1000
                ensures final(self).value == old(self).value + 1
            {
                self.value = self.value + 1;
            }
        }

        pub fn add_with_ghost_hint(left: i64, right: i64) -> (result: i64)
            requires i64::MIN as int <= left as int + right as int,
                left as int + right as int <= i64::MAX as int,
            ensures result as int == left as int + right as int
        {
            proof {
                assert(left as int + right as int == right as int + left as int);
            }
            left + right
        }

        pub fn ghost_helper_erasure(value: u64) -> (result: u64)
            requires value < 1000
            ensures result == value + 1
        {
            proof {
                recursive_count_is_n(value as nat);
            }
            value + 1
        }
    }
}

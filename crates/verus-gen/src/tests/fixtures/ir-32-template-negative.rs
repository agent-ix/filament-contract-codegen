// SPDX-License-Identifier: AGPL-3.0-or-later
// Negative controls for FR-350 and TC-267. Each selected function must fail.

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

        pub fn broken_exact_scope(left: i64, right: i64) -> (result: i64)
            ensures result as int == left as int + right as int
        {
            left + right
        }

        pub proof fn broken_ghost_hint(value: int)
            ensures value > 0
        {
            assert(value > 0);
        }

        pub fn broken_loop_invariant(n: u64) -> (result: u64)
            requires n <= 1000
            ensures result as int == (n as int) * ((n as int) + 1) / 2
        {
            let mut i: u64 = 0;
            let mut sum: u64 = 0;
            while i < n
                invariant
                    i <= n,
                    sum as int == i as int,
                decreases n - i,
            {
                i = i + 1;
                sum = sum + i;
            }
            sum
        }

        pub fn wrong_after_ghost_hint(value: u64) -> (result: u64)
            requires value < 1000
            ensures result == value + 1
        {
            proof {
                recursive_count_is_n(value as nat);
            }
            value + 2
        }

        impl Counter {
            pub fn broken_mutable_postcondition(&mut self)
                requires self.value < 1000
                ensures final(self).value == old(self).value + 1
            {
                self.value = self.value + 2;
            }
        }

    }
}

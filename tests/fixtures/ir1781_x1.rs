// SPDX-License-Identifier: AGPL-3.0-or-later
//! Handwritten subject for the pinned Kani X1 controls.

pub(crate) fn admitted(_flag: bool, signed: i8, unsigned: u16) -> bool {
    (-3..=-2).contains(&signed) && (258..=259).contains(&unsigned)
}

pub(crate) fn score(flag: bool, signed: i8, unsigned: u16) -> i32 {
    i32::from(unsigned) + if flag { i32::from(signed) } else { 0 }
}

pub(crate) fn healthy_holds(flag: bool, signed: i8, unsigned: u16) -> bool {
    score(flag, signed, unsigned) >= 255
}

pub(crate) fn mutant_holds(flag: bool, signed: i8, unsigned: u16) -> bool {
    score(flag, signed, unsigned) >= 256
}

#[cfg(kani)]
mod x1 {
    use super::{admitted, healthy_holds, mutant_holds};

    #[inline(never)]
    fn counted(limit: u8) -> u8 {
        let mut count = 0;
        while count < limit {
            count += 1;
        }
        count
    }

    fn check_loop(length: u8) {
        let limit: u8 = kani::any();
        kani::assume(limit == length);
        let actual = counted(limit);
        kani::cover!(true, "x1 loop reached exit");
        assert_eq!(actual, limit, "x1 loop count");
    }

    #[kani::proof]
    fn loop_zero() {
        check_loop(0);
    }

    #[kani::proof]
    fn loop_one() {
        check_loop(1);
    }

    #[kani::proof]
    fn loop_four() {
        check_loop(4);
    }

    #[kani::proof]
    fn false_guard() {
        let flag: bool = kani::any();
        kani::assume(flag && !flag);
        kani::cover!(true, "x1 false guard cover");
        assert!(!flag, "x1 unreachable assertion");
    }

    #[kani::proof]
    fn missing_cover() {
        let input: u8 = kani::any();
        assert_eq!(input ^ input, 0, "x1 property without mandatory cover");
    }

    #[inline(never)]
    fn plus_one(value: u16) -> u16 {
        value.wrapping_add(1)
    }

    fn matching_stub(value: u16) -> u16 {
        value.wrapping_add(1)
    }

    fn wrong_stub(value: u16) -> u16 {
        value.wrapping_add(2)
    }

    fn check_callee() {
        let input: u16 = kani::any();
        let actual = plus_one(input);
        kani::cover!(true, "x1 callee return reached");
        assert!(actual == input.wrapping_add(1), "x1 stub equivalence");
    }

    #[kani::proof]
    #[kani::stub(plus_one, matching_stub)]
    fn healthy_stub() {
        check_callee();
    }

    #[kani::proof]
    #[kani::stub(plus_one, wrong_stub)]
    fn mutated_stub() {
        check_callee();
    }

    #[inline(never)]
    fn count_down(input: u8) -> u8 {
        if input == 0 {
            0
        } else {
            1 + count_down(input - 1)
        }
    }

    #[kani::proof]
    fn recursion() {
        let input: u8 = kani::any();
        kani::assume(input <= 3);
        let actual = count_down(input);
        kani::cover!(input == 3, "x1 deepest recursive input");
        assert_eq!(actual, input, "x1 recursive count");
    }

    #[kani::proof]
    fn panic_control() {
        let should_panic: bool = kani::any();
        kani::cover!(should_panic, "x1 panic input");
        if should_panic {
            panic!("x1 observed panic");
        }
    }

    fn draws() -> (bool, i8, u16) {
        let flag = kani::any();
        let signed = kani::any();
        let unsigned = kani::any();
        kani::assume(admitted(flag, signed, unsigned));
        (flag, signed, unsigned)
    }

    #[kani::proof]
    fn healthy_assertion() {
        let (flag, signed, unsigned) = draws();
        kani::cover!(flag && signed == -3 && unsigned == 258, "x1 edge input");
        assert!(
            healthy_holds(flag, signed, unsigned),
            "x1 healthy threshold"
        );
    }

    #[kani::proof]
    fn assertion_mutant() {
        let (flag, signed, unsigned) = draws();
        kani::cover!(
            flag && signed == -3 && unsigned == 259,
            "x1 mutant passing edge input"
        );
        assert!(mutant_holds(flag, signed, unsigned), "x1 wrong threshold");
    }

    #[kani::proof]
    fn second_failure() {
        let value: u8 = kani::any();
        kani::assume(value == 7);
        kani::cover!(true, "x1 second assertion reached");
        assert!(super::second_holds(value), "x1 second assertion failed");
    }

    #[kani::proof]
    fn distinct_second_failure() {
        let value: u8 = kani::any();
        kani::assume(super::distinct_second_admitted(value));
        kani::cover!(value == 6, "x1 distinct second cover");
        assert!(
            super::second_holds(value),
            "x1 distinct second assertion failed"
        );
    }
}

pub(crate) fn distinct_second_admitted(value: u8) -> bool {
    matches!(value, 6 | 7)
}

pub(crate) fn second_holds(value: u8) -> bool {
    value < 7
}

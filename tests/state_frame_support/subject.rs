//! The operation subject of the state-frame fixture, compiled natively by the test binary and
//! embedded byte-for-byte in every Kani crate that proves a harness over it.
//!
//! Each variant acts at the all-zero valuation, and `deposit_debiting` at every valuation;
//! `deposit` and `deposit_touching_audit` act at every `balance` below 1000. Kani prints one
//! playback per distinct input valuation, so a defect that shows at a valuation the non-vacuity
//! cover also takes is the case a harness that places its cover before its assertion loses: the
//! cover's playback is printed and the failure reads as one with no counterexample (IR-451).
//! These subjects keep that case in the lane rather than seeding around it.

/// The operation's state: the two fields the domain package declares.
#[derive(Clone)]
pub struct Account {
    /// The field the operation's frame grants.
    pub balance: i64,
    /// The field no frame grants.
    pub audit: i64,
}

/// Tuple-valued state carrier for Codegen tuple projection fixtures.
pub struct TupleAccount {
    pub balance: (i32, i32),
    pub audit: i64,
}

impl TupleAccount {
    pub fn deposit(&mut self) {}
}

pub enum PayloadKind {
    A(i64),
    B(bool),
    C,
}

pub enum WrongPayloadKind {
    A(bool),
    B(i64),
    C,
}

/// The two scalar fields of the checked composite Option fixture.
pub struct Pair {
    /// Bounded integer payload.
    pub n: i64,
    /// Boolean payload.
    pub flag: bool,
}

impl Account {
    pub fn deposit(&mut self) {
        deposit(self);
    }

    pub fn deposit_narrow_range(&mut self) {
        if self.balance < 500 {
            self.balance += 1;
        }
    }

    pub fn deposit_touching_audit(&mut self) {
        deposit_touching_audit(self);
    }

    pub fn deposit_debiting(&mut self) {
        deposit_debiting(self);
    }

    pub fn deposit_debiting_within_range(&mut self) {
        deposit_debiting_within_range(self);
    }

    pub fn withdraw(&mut self) {
        deposit_debiting_within_range(self);
    }

    pub fn deposit_by_amount(&mut self, amount: i64) {
        self.balance = self.balance.saturating_add(amount).min(1000);
    }

    pub fn deposit_by_boolean_tuple(&mut self, amount: (bool, bool)) -> bool {
        let (first, second) = amount;
        !first || second
    }

    pub fn deposit_by_integer_tuple(&mut self, amount: (i32, i32)) -> bool {
        amount.0 <= 1000 && amount.1 <= 1000
    }

    pub fn deposit_by_amount_result(&mut self, amount: i64) -> bool {
        self.deposit_by_amount(amount);
        true
    }

    pub fn check_option(&mut self, amount: Option<i64>) -> bool {
        amount.is_none_or(|value| value <= 1000)
    }

    pub fn check_record_option(&mut self, amount: Option<Pair>) -> bool {
        amount.is_none_or(|value| value.n <= 1000)
    }

    pub fn check_tuple_option(&mut self, amount: Option<(i64, bool)>) -> bool {
        amount.is_none_or(|(value, flag)| value <= 1000 && flag)
    }

    pub fn check_tuple_option_qualified(
        &mut self,
        amount: Option<(::core::primitive::i64, ::std::primitive::bool)>,
    ) -> bool {
        amount.is_none_or(|(value, flag)| value <= 1000 && flag)
    }

    pub fn check_case(&mut self, amount: i64) -> bool {
        amount == 1
    }

    pub fn check_case_arithmetic(&mut self, amount: i64, other: i64) -> bool {
        (match amount {
            0 => other + 1,
            1 => other * 2,
            _ => 0,
        }) >= 1000
    }

    pub fn check_payload_case(&mut self, other: i64, amount: PayloadKind) -> bool {
        match amount {
            PayloadKind::A(value) => value == other,
            PayloadKind::B(flag) => flag,
            PayloadKind::C => false,
        }
    }

    pub fn return_payload_case(&mut self, amount: i64) -> PayloadKind {
        PayloadKind::A(if amount == 0 { 1 } else { amount })
    }

    pub fn return_wrong_payload_case(&mut self, _amount: i64) -> WrongPayloadKind {
        WrongPayloadKind::C
    }

    pub fn map_payload_case(&mut self, amount: PayloadKind) -> PayloadKind {
        amount
    }
}

/// Credits one unit to `balance`, the field the frame grants.
pub fn deposit(account: &mut Account) {
    if account.balance < 1000 {
        account.balance += 1;
    }
}

/// Seeded defect: also rewrites `audit`, which the frame does not grant, at every valuation the
/// operation credits, the all-zero one among them.
pub fn deposit_touching_audit(account: &mut Account) {
    if account.balance < 1000 {
        account.balance += 1;
        account.audit = account.audit.wrapping_add(1);
    }
}

/// Seeded defect: debits instead of crediting, at every valuation.
pub fn deposit_debiting(account: &mut Account) {
    account.balance = account.balance.wrapping_sub(1);
}

/// Seeded defect: debits instead of crediting, but never below the floor of `balance`'s declared
/// range. It violates the postcondition at every valuation but the floor, and its post state
/// always lies inside the model's range. The separate `deposit_debiting` case exercises an exact
/// out-of-range post-state observation at the range floor.
pub fn deposit_debiting_within_range(account: &mut Account) {
    if account.balance > 0 {
        account.balance -= 1;
    }
}

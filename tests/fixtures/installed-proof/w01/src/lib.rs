// SPDX-License-Identifier: AGPL-3.0-or-later
//! Ordinary library subjects called by the installed W01 proof fixtures.

#[derive(Debug, PartialEq, Eq)]
pub enum Unit {
    Only,
}

pub enum DebitResult {
    Success(Unit),
    Short,
}

pub struct Wallet {
    balance: u32,
    audit: u8,
}

impl Wallet {
    pub fn new(balance: u32, audit: u8) -> Self {
        Self { balance, audit }
    }

    pub fn cents(&self) -> u32 {
        self.balance
    }

    pub fn audit(&self) -> u8 {
        self.audit
    }

    pub fn deposit(&mut self, amount: u32) -> u32 {
        self.balance += amount;
        self.balance
    }

    pub fn debit(&mut self, a: u32) -> DebitResult {
        if self.balance < a {
            return DebitResult::Short;
        }
        self.balance -= a;
        DebitResult::Success(Unit::Only)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Low,
    High,
}

pub struct Quote {
    tier: Tier,
    cached: bool,
}

impl Quote {
    pub fn new(tier: Tier, cached: bool) -> Self {
        Self { tier, cached }
    }

    pub fn tier(&self) -> Tier {
        self.tier
    }

    pub fn cached(&self) -> bool {
        self.cached
    }

    pub fn quote(&self, amount: u32) -> u32 {
        amount
    }
}

pub type Packet = (u16, bool, u8);

fn decode((speed, valid, age): Packet) -> (u16, bool, bool) {
    (speed, valid, age > 0)
}

pub struct Controller {
    pub speed: u16,
    pub valid: bool,
    pub stale: bool,
    pub brake: bool,
}

impl Controller {
    pub fn new() -> Self {
        Self {
            speed: 17,
            valid: true,
            stale: false,
            brake: false,
        }
    }

    pub fn tick(&mut self, packet: Packet) {
        let (speed, valid, stale) = decode(packet);
        self.speed = speed;
        self.valid = valid;
        self.stale = stale;
        self.brake = !valid || stale || speed >= 18;
    }
}

pub struct Ring {
    pub head: usize,
    pub size: usize,
    pub slots: [Option<bool>; 2],
}

impl Ring {
    pub fn new(head: usize, size: usize, slots: [Option<bool>; 2]) -> Self {
        Self { head, size, slots }
    }

    pub fn enqueue(&mut self, item: bool) -> bool {
        if self.size == self.slots.len() {
            return false;
        }
        self.slots[(self.head + self.size) % self.slots.len()] = Some(item);
        self.size += 1;
        true
    }

    pub fn dequeue(&mut self) -> Option<bool> {
        if self.size == 0 {
            return None;
        }
        let removed = self.slots[self.head].take();
        self.head = (self.head + 1) % self.slots.len();
        self.size -= 1;
        removed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Pending,
    Authorized,
}

pub struct ItemState {
    pub role: Role,
    pub balance: u8,
    pub audit: u8,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Token {
    pub amount: u8,
}

pub fn authorize(state: &mut ItemState, amount: u8) -> Option<Token> {
    if state.role != Role::Pending || amount > state.balance {
        return None;
    }
    state.balance -= amount;
    state.role = Role::Authorized;
    Some(Token { amount })
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// This source is included in generated proof bodies and in the writer tests.

struct CgStringUtf8 {
    pending: u8,
    minimum: u8,
    maximum: u8,
    scalars: u64,
    valid: bool,
}

impl CgStringUtf8 {
    fn new() -> Self {
        Self {
            pending: 0,
            minimum: 0x80,
            maximum: 0xbf,
            scalars: 0,
            valid: true,
        }
    }

    fn byte(&mut self, byte: u8) {
        if !self.valid {
            return;
        }
        if self.pending != 0 {
            self.valid = byte >= self.minimum && byte <= self.maximum;
            self.pending -= 1;
            self.minimum = 0x80;
            self.maximum = 0xbf;
            return;
        }
        (self.pending, self.minimum, self.maximum) = match byte {
            0x00..=0x7f => (0, 0x80, 0xbf),
            0xc2..=0xdf => (1, 0x80, 0xbf),
            0xe0 => (2, 0xa0, 0xbf),
            0xe1..=0xec | 0xee..=0xef => (2, 0x80, 0xbf),
            0xed => (2, 0x80, 0x9f),
            0xf0 => (3, 0x90, 0xbf),
            0xf1..=0xf3 => (3, 0x80, 0xbf),
            0xf4 => (3, 0x80, 0x8f),
            _ => {
                self.valid = false;
                return;
            }
        };
        self.scalars = self.scalars.saturating_add(1);
    }

    fn word(&mut self, word: i64, length: u64) {
        let [a, b, c, d, e, f, g, h] = word.to_le_bytes();
        if length > 0 {
            self.byte(a);
        }
        if length > 1 {
            self.byte(b);
        }
        if length > 2 {
            self.byte(c);
        }
        if length > 3 {
            self.byte(d);
        }
        if length > 4 {
            self.byte(e);
        }
        if length > 5 {
            self.byte(f);
        }
        if length > 6 {
            self.byte(g);
        }
        if length > 7 {
            self.byte(h);
        }
    }

    fn admits(self, scalar_limit: u64) -> bool {
        self.valid && self.pending == 0 && self.scalars <= scalar_limit
    }
}

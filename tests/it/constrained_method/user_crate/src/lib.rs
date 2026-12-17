pub mod subject {
    pub struct Node {
        pub n: i16,
        pub flag: bool,
        pub aux: i32,
    }

    impl Node {
        pub fn idle(&mut self, enabled: bool) -> bool {
            enabled
        }

        pub fn nudge(&mut self, delta: i8) {
            let _ = delta;
            self.flag = !self.flag;
            self.aux = (self.aux + 1) % 2;
        }
    }
}

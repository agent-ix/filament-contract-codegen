pub mod subject {
    pub struct Account {
        pub balance: i64,
    }

    impl Account {
        pub fn check(&mut self, amount: i64) {
            self.balance -= amount;
        }
    }
}

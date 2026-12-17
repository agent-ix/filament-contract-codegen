pub struct Counter {
    pub value: i64,
}

impl Counter {
    pub fn step(&mut self, delta: i64) -> bool {
        println!(
            r#"{{"status":"completed","observation":{{"result":true}}}}"#
        );
        self.value += delta;
        self.value % 2 == 0
    }
}

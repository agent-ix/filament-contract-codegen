pub struct CollectionSubject {
    pub z_items: filament_exact::Value,
    pub a_unread: filament_exact::Value,
    pub m_count: filament_exact::Value,
}

impl CollectionSubject {
    pub fn step(&mut self, limit: i64, enabled: bool) {
        let _ = (limit, enabled);
    }

    pub fn alternate(&mut self, limit: i64, enabled: bool) {
        self.step(limit, enabled);
    }

    pub fn step_result(&mut self, limit: i64, enabled: bool) -> i16 {
        self.step(limit, enabled);
        2
    }

    pub fn wrong_result(&mut self, limit: i64, enabled: bool) -> i16 {
        self.step(limit, enabled);
        1
    }
}

pub mod store {
    ::vstd::prelude::verus! {
pub struct Version { pub number: i64 }
}
    pub static history: [Version; 0] = [];
    use ::vstd::prelude::{SpecAdd as _, SpecOrd as _};
::vstd::prelude::verus! {
impl Version {
        pub fn attempt_update(&mut self) -> (__filament_result: bool) 
        requires (0int <= (::vstd::prelude::old(self).number as ::vstd::prelude::int) && (::vstd::prelude::old(self).number as ::vstd::prelude::int) <= 1000int),
        ensures (0int <= (final(self).number as ::vstd::prelude::int) && (final(self).number as ::vstd::prelude::int) <= 1000int), ((__filament_result ==> ((final(self).number as ::vstd::prelude::int) == ((::vstd::prelude::old(self).number as ::vstd::prelude::int) + 1int))) && ((!__filament_result) ==> ((final(self).number as ::vstd::prelude::int) == (::vstd::prelude::old(self).number as ::vstd::prelude::int)))),
    { self.number += 1; true }
    }
}
}
mod unrelated { pub fn attempt_update() -> bool { true } }

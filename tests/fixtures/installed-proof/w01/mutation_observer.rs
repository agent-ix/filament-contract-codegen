// SPDX-License-Identifier: AGPL-3.0-or-later
//! Observe one authored witness in the ordinary or independently edited crate.

#[allow(dead_code)]
mod subject;

fn observe(key: &str, value: impl std::fmt::Display) {
    println!("{key}\t{value}");
}

fn argument<T: std::str::FromStr>(args: &[String], index: usize) -> T
where
    T::Err: std::fmt::Debug,
{
    args[index].parse().expect("authored witness value")
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args[0].as_str() {
        "deposit" => {
            let mut wallet = subject::Wallet::new(argument(&args, 1), argument(&args, 3));
            let result = wallet.deposit(argument(&args, 2));
            observe("observed_balance", wallet.cents());
            observe("observed_result", result);
        }
        "withdrawal" => {
            let audit = argument(&args, 3);
            let mut wallet = subject::Wallet::new(argument(&args, 1), audit);
            let tag = if wallet.debit(argument(&args, 2)).is_ok() {
                "success"
            } else {
                "short"
            };
            observe("observed_tag", tag);
            observe("observed_audit", wallet.audit());
            observe("frame_holds", wallet.audit() == audit);
        }
        "relation" => {
            let tier = match args[1].as_str() {
                "Low" => subject::Tier::Low,
                "High" => subject::Tier::High,
                _ => panic!("unknown authored tier"),
            };
            let left = subject::Quote::new(tier, argument(&args, 3));
            let right = subject::Quote::new(tier, argument(&args, 4));
            let amount = argument(&args, 2);
            observe("left_result", left.quote(amount));
            observe("right_result", right.quote(amount));
        }
        "brake" => {
            let mut controller = subject::Controller::new();
            controller.tick((argument(&args, 1), argument(&args, 2), argument(&args, 3)));
            observe("observed_speed", controller.speed);
            observe("observed_stale", controller.stale);
            observe("observed_brake", controller.brake);
        }
        "queue" => {
            let head = argument::<usize>(&args, 1);
            let items = &args[2];
            let mut slots = [None; 2];
            for (offset, letter) in items.chars().enumerate() {
                slots[(head + offset) % 2] = Some(letter == 'B');
            }
            let mut ring = subject::Ring::new(head, items.len(), slots);
            let result = match ring.dequeue() {
                Some(false) => "A",
                Some(true) => "B",
                None => "none",
            };
            let valid = ring.head < 2
                && ring.size <= 2
                && ring.slots[ring.head].is_some() == (ring.size > 0)
                && ring.slots[1 - ring.head].is_some() == (ring.size == 2);
            observe("observed_head", ring.head);
            observe("result", result);
            observe("representation_valid", valid);
        }
        "role" => {
            let audit = argument(&args, 3);
            let mut state = subject::ItemState {
                role: subject::Role::Pending,
                balance: argument(&args, 1),
                audit,
            };
            if let Some(token) = subject::authorize(&mut state, argument(&args, 2)) {
                observe("observed_token", token.amount);
            }
            observe("observed_audit", state.audit);
            observe("frame_holds", state.audit == audit);
        }
        _ => panic!("unknown authored operation"),
    }
}

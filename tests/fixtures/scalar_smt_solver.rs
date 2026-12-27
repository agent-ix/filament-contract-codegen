// SPDX-License-Identifier: AGPL-3.0-or-later
//! A subprocess fixture that preserves the solver stream and process boundary.

use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::PathBuf,
    process::{self, Command},
    thread,
    time::Duration,
};

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let mode = args.next().expect("fixture mode");
    match mode.to_str() {
        Some("--version") => {
            record_launch(b"cvc5 probe\n")?;
            return io::stdout().write_all(b"cvc5 1.4.2\n");
        }
        Some("-version") => {
            record_launch(b"z3 probe\n")?;
            return io::stdout().write_all(b"Z3 version 4.16.0\n");
        }
        Some("descendant") => {}
        _ => record_launch(b"query\n")?,
    }
    let capture = PathBuf::from(args.next().expect("query capture path"));
    if mode == "descendant" {
        let lease = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(capture.with_extension("lease"))?;
        lease.lock()?;
        let mut evidence = OpenOptions::new().append(true).open(capture)?;
        evidence.write_all(b"\n--qsl3125-run--\n")?;
        thread::sleep(Duration::from_secs(5));
        evidence.write_all(b"\n--qsl3125-descendant-expired--\n")?;
        return Ok(());
    }
    let response = args.next().expect("solver response");
    let mut query = Vec::new();
    io::stdin().read_to_end(&mut query)?;
    if mode == "descendant-test" {
        fs::write(&capture, query)?;
        let mut child = Command::new(env::current_exe()?)
            .arg("descendant")
            .arg(&capture)
            .spawn()?;
        child.wait()?;
    } else {
        query.extend_from_slice(b"\n--qsl3125-run--\n");
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&capture)?
            .write_all(&query)?;
        match mode.to_str().expect("UTF-8 fixture mode") {
            "immediate" | "nonzero" => {}
            "wall-clock" => thread::sleep(Duration::from_secs(12)),
            "primary-delay" => thread::sleep(Duration::from_secs(13)),
            "z3-delay" => thread::sleep(Duration::from_secs(40)),
            "memory" => {
                let pressure = vec![1_u8; 64 * 1024 * 1024];
                std::hint::black_box(pressure);
            }
            other => panic!("unexpected solver fixture mode {other}"),
        }
    }
    io::stdout().write_all(response.as_encoded_bytes())?;
    if mode == "primary-delay" || mode == "z3-delay" {
        OpenOptions::new()
            .append(true)
            .open(&capture)?
            .write_all(b"--qsl3125-completed--\n")?;
    }
    if mode == "nonzero" {
        process::exit(7);
    }
    Ok(())
}

// A probe receives no query capture argument. Its executable path identifies
// the fixture's receipt file, independently of the exact query capture.
fn record_launch(receipt: &[u8]) -> io::Result<()> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(env::current_exe()?.with_extension("launches"))?
        .write_all(receipt)
}

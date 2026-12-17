//! The initial process in a memory scope. It execs the target only with the parent's grant.

use std::{
    env,
    ffi::OsStr,
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{FromRawFd, OwnedFd, RawFd},
        unix::{ffi::OsStrExt, net::UnixStream, process::CommandExt},
    },
    process::{Command, ExitCode},
};

mod scope_gate_wire;
use scope_gate_wire::{GRANT, READY};

fn main() -> ExitCode {
    match wait_and_exec() {
        Ok(()) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("memory scope waiter: {error}");
            ExitCode::FAILURE
        }
    }
}

fn wait_and_exec() -> io::Result<()> {
    let mut input = env::args().skip(1);
    let mut descriptor = || {
        input
            .next()
            .and_then(|arg| arg.parse::<RawFd>().ok())
            .filter(|fd| *fd >= 3)
            .ok_or_else(|| io::Error::other("scope waiter did not receive a descriptor"))
    };
    let image = descriptor()?;
    let args = descriptor()?;
    let socket = descriptor()?;
    let arg_count = input
        .next()
        .and_then(|arg| arg.parse::<usize>().ok())
        .ok_or_else(|| io::Error::other("scope waiter did not receive an argument count"))?;

    // SAFETY: the launcher gives this private entry point three distinct, open descriptors:
    // its embedded image, its sealed payload and its gate socket. Each is adopted once.
    let (image, args, socket) = unsafe {
        (
            OwnedFd::from_raw_fd(image),
            File::from_raw_fd(args),
            UnixStream::from_raw_fd(socket),
        )
    };
    drop(image);
    let mut socket = socket;
    socket.write_all(&[READY])?;
    socket.write_all(&std::process::id().to_le_bytes())?;
    let mut token = [0];
    match socket.read_exact(&mut token) {
        Ok(()) if token == [GRANT] => drop(socket),
        Ok(()) => return Err(io::Error::other("invalid memory scope grant")),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
        Err(error) => return Err(error),
    }

    let mut payload = Vec::new();
    io::BufReader::new(args).read_to_end(&mut payload)?;
    let mut fields = payload
        .strip_suffix(&[0])
        .ok_or_else(|| io::Error::other("invalid memory scope payload"))?
        .split(|&byte| byte == 0)
        .map(OsStr::from_bytes);
    let program = fields
        .next()
        .ok_or_else(|| io::Error::other("missing memory scope target"))?;
    let mut command = Command::new(program);
    for _ in 0..arg_count {
        command.arg(
            fields
                .next()
                .ok_or_else(|| io::Error::other("missing memory scope target argument"))?,
        );
    }
    for entry in fields {
        let bytes = entry.as_bytes();
        if let Some(equals) = bytes.iter().position(|&byte| byte == b'=') {
            command.env(
                OsStr::from_bytes(&bytes[..equals]),
                OsStr::from_bytes(&bytes[equals + 1..]),
            );
        } else {
            command.env_remove(entry);
        }
    }
    Err(command.exec())
}

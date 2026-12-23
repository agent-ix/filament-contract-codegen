//! Parent side of the private readiness gate for memory-scoped launches.

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    thread,
    time::{Duration, Instant},
};

use ix_trace_rs::implements;

use crate::{
    memory::{check_manager_stop, PreflightError},
    scope_gate_wire::{GRANT, READY, READY_MESSAGE_LEN},
};

pub(super) struct ScopeGate(UnixStream);

impl ScopeGate {
    #[implements("FR-028-AC-21", "FR-045-AC-3")]
    pub(super) fn authorize<T>(
        mut self,
        cancel: &filament_exact::Cancel,
        deadline: Option<Instant>,
        confirm: impl FnOnce(u32) -> Result<T, PreflightError>,
    ) -> Result<T, PreflightError> {
        self.0.set_nonblocking(true).map_err(PreflightError::Host)?;
        let mut message = [0; READY_MESSAGE_LEN];
        let mut received = 0;
        loop {
            check_manager_stop((cancel, deadline))?;
            match self.0.read(&mut message[received..]) {
                Ok(count) if count > 0 => {
                    received += count;
                    if received == message.len() {
                        if message[0] != READY {
                            return Err(PreflightError::Host(io::Error::other(
                                "memory scope waiter sent an invalid readiness message",
                            )));
                        }
                        let waiter = u32::from_le_bytes(message[1..].try_into().map_err(|_| {
                            PreflightError::Host(io::Error::other(
                                "memory scope waiter sent an invalid process identity",
                            ))
                        })?);
                        if waiter == 0 {
                            return Err(PreflightError::Host(io::Error::other(
                                "memory scope waiter sent an invalid process identity",
                            )));
                        }
                        let scope = confirm(waiter)?;
                        check_manager_stop((cancel, deadline))?;
                        self.0.write_all(&[GRANT]).map_err(PreflightError::Host)?;
                        return Ok(scope);
                    }
                }
                Ok(_) => {
                    return Err(PreflightError::Host(io::Error::other(
                        "memory scope waiter exited or did not send readiness",
                    )));
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(PreflightError::Host(error)),
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) use linux::prepare;

#[cfg(target_os = "linux")]
#[allow(unsafe_code)] // Passing inherited descriptors requires a pre-exec hook.
mod linux {
    use std::{
        ffi::CStr,
        fs::File,
        io::{self, Seek, Write},
        os::{
            fd::AsRawFd,
            unix::{ffi::OsStrExt, net::UnixStream, process::CommandExt},
        },
        process::Command,
    };

    use rustix::{
        fs::{fcntl_add_seals, memfd_create, MemfdFlags, SealFlags},
        io::{fcntl_setfd, Errno, FdFlags},
    };

    use super::ScopeGate;

    pub(crate) fn prepare(
        scope: Option<Command>,
        target: &Command,
    ) -> io::Result<(Command, ScopeGate)> {
        let mut image = memfd(c"scope-waiter", true)?;
        image.write_all(include_bytes!(concat!(env!("OUT_DIR"), "/scope-waiter")))?;
        seal(&image)?;
        // exec rejects an inode while any descriptor still has it open for writing.
        let executable = File::open(format!("/proc/self/fd/{}", image.as_raw_fd()))?;
        drop(image);

        // Keep raw argv and environment changes out of systemd-run's argument expansion.
        let mut arguments = memfd(c"scope-arguments", false)?;
        let mut field = |bytes: &[u8]| {
            if bytes.contains(&0) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "memory scope target contains an interior nul byte",
                ));
            }
            arguments.write_all(bytes)?;
            arguments.write_all(&[0])
        };
        field(target.get_program().as_bytes())?;
        let argument_count = target.get_args().len();
        for argument in target.get_args() {
            field(argument.as_bytes())?;
        }
        for (key, value) in target.get_envs() {
            let mut environment = key.as_bytes().to_vec();
            if key.as_bytes().contains(&b'=') || environment.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "memory scope target has an invalid environment key",
                ));
            }
            if let Some(value) = value {
                environment.push(b'=');
                environment.extend_from_slice(value.as_bytes());
            }
            field(&environment)?;
        }
        arguments.rewind()?;
        seal(&arguments)?;

        let (parent, child) = UnixStream::pair()?;
        let path = format!("/proc/self/fd/{}", executable.as_raw_fd());
        let mut command = match scope {
            Some(mut command) => {
                command.arg(path);
                command
            }
            None => Command::new(path),
        };
        command.args([
            executable.as_raw_fd().to_string(),
            arguments.as_raw_fd().to_string(),
            child.as_raw_fd().to_string(),
            argument_count.to_string(),
        ]);
        if let Some(directory) = target.get_current_dir() {
            command.current_dir(directory);
        }
        // SAFETY: Only the forked child runs these async-signal-safe fcntl operations.
        // The closure owns the descriptors through spawn. The parent endpoint remains
        // CLOEXEC, so the waiter cannot hold open its own source of grants.
        unsafe {
            command.pre_exec(move || {
                fcntl_setfd(&executable, FdFlags::empty())?;
                fcntl_setfd(&arguments, FdFlags::empty())?;
                fcntl_setfd(&child, FdFlags::empty())?;
                Ok(())
            });
        }
        Ok((command, ScopeGate(parent)))
    }

    fn memfd(name: &CStr, executable: bool) -> io::Result<File> {
        let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
        let fd = if executable {
            memfd_create(name, flags | MemfdFlags::EXEC).or_else(|error| match error {
                // Linux before 6.3 has executable memfds without the explicit flag.
                Errno::INVAL => memfd_create(name, flags),
                error => Err(error),
            })?
        } else {
            memfd_create(name, flags)?
        };
        Ok(File::from(fd))
    }

    fn seal(file: &File) -> io::Result<()> {
        fcntl_add_seals(
            file,
            SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::SEAL,
        )?;
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
pub(super) fn prepare(
    _scope: Option<std::process::Command>,
    _target: &std::process::Command,
) -> io::Result<(std::process::Command, ScopeGate)> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "memory scope launch requires Linux",
    ))
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests {
    use std::{
        ffi::OsStr,
        fs,
        os::unix::ffi::OsStrExt,
        process::{Command, Stdio},
        time::Duration,
    };

    use filament_exact::{Cancel, CancelCause};
    use ix_trace_rs::trace;

    use super::*;
    use crate::memory::{fresh_memory_unit, PreflightStop};

    fn deadline() -> Option<Instant> {
        Some(Instant::now() + Duration::from_secs(5))
    }

    #[trace("FR-028-AC-21", "FR-045-AC-3", "TC-039", "TC-059")]
    #[test]
    fn scope_gate_cancelled_before_readiness_never_grants() {
        let (parent, mut waiter) = UnixStream::pair().unwrap();
        let cancel = Cancel::new();
        cancel.cancel(CancelCause::Requested);
        let result = ScopeGate(parent).authorize(&cancel, deadline(), |_| {
            panic!("cancellation before READY must prevent policy confirmation")
        });
        assert!(matches!(
            result,
            Err::<(), _>(PreflightError::Stop(PreflightStop::Cancelled(
                CancelCause::Requested
            )))
        ));
        assert_eq!(waiter.read(&mut [0]).unwrap(), 0, "waiter receives EOF");
    }

    #[trace("FR-028-AC-21", "FR-045-AC-3", "TC-039", "TC-059")]
    #[test]
    fn scope_gate_cancelled_after_readiness_never_execs_the_target() {
        let marker = std::env::temp_dir().join(fresh_memory_unit());
        let mut target = Command::new("/usr/bin/touch");
        target.arg(&marker);
        let (mut command, gate) = prepare(None, &target).unwrap();
        let mut launcher = command.spawn().unwrap();
        let expected_waiter_pid = launcher.id();
        let cancel = Cancel::new();
        let result = gate.authorize(&cancel, deadline(), |waiter_pid| {
            // This closure runs only after the real waiter sends READY.
            assert_eq!(waiter_pid, expected_waiter_pid);
            cancel.cancel(CancelCause::Requested);
            Ok(())
        });
        assert!(matches!(
            result,
            Err(PreflightError::Stop(PreflightStop::Cancelled(
                CancelCause::Requested
            )))
        ));
        assert!(!launcher.wait().unwrap().success());
        assert!(!marker.exists());
    }

    #[trace("FR-028-AC-21", "FR-045-AC-3", "TC-039", "TC-059")]
    #[test]
    fn scope_gate_disconnection_never_execs_the_target() {
        let marker = std::env::temp_dir().join(fresh_memory_unit());
        let mut target = Command::new("/usr/bin/touch");
        target.arg(&marker);
        let (mut command, mut gate) = prepare(None, &target).unwrap();
        let mut waiter = command.spawn().unwrap();
        gate.0
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut message = [0; READY_MESSAGE_LEN];
        gate.0.read_exact(&mut message).unwrap();
        assert_eq!(message[0], READY);
        drop(gate);
        assert!(!waiter.wait().unwrap().success());
        assert!(!marker.exists());
    }

    #[trace("FR-028-AC-21", "FR-045-AC-3", "TC-039", "TC-059")]
    #[test]
    fn scope_gate_exec_preserves_target_arguments_environment_and_stdio() {
        let raw = b"${HOME} \t\xff";
        let mut target = Command::new("/usr/bin/printf");
        target.args([
            OsStr::new("<%s><%s>"),
            OsStr::from_bytes(raw),
            OsStr::new(""),
        ]);
        let (mut command, gate) = prepare(None, &target).unwrap();
        let child = command.stdout(Stdio::piped()).spawn().unwrap();
        gate.authorize(&Cancel::new(), deadline(), |_| Ok(()))
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, [b"<", raw as &[u8], b"><>"].concat());

        let mut target = Command::new("/usr/bin/env");
        target
            .env("SCOPE_GATE_VALUE", OsStr::from_bytes(raw))
            .env_remove("PATH");
        let (mut command, gate) = prepare(None, &target).unwrap();
        let child = command.stdout(Stdio::piped()).spawn().unwrap();
        gate.authorize(&Cancel::new(), deadline(), |_| Ok(()))
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let mut lines = output.stdout.split(|&byte| byte == b'\n');
        assert!(!lines.clone().any(|line| line.starts_with(b"PATH=")));
        assert!(lines.any(|line| line == [b"SCOPE_GATE_VALUE=", raw as &[u8]].concat()));

        let dir = std::env::temp_dir().join(fresh_memory_unit());
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("relative"), b"cwd ").unwrap();
        let mut target = Command::new("/bin/cat");
        target.args(["relative", "-"]).current_dir(&dir);
        let (mut command, gate) = prepare(None, &target).unwrap();
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        gate.authorize(&Cancel::new(), deadline(), |_| Ok(()))
            .unwrap();
        child.stdin.take().unwrap().write_all(b"stdin").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"cwd stdin");
        fs::remove_dir_all(dir).unwrap();
    }
}

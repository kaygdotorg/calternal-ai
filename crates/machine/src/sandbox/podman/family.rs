//! Linux process-family termination for a private Podman PID namespace.
use super::{SandboxError, SandboxResult};
use calternal_fsio::beneath::Folder;
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use std::{
    os::fd::OwnedFd,
    path::{Path, PathBuf},
};
use tokio::io::{Interest, unix::AsyncFd};

pub(super) struct Family {
    fd: AsyncFd<OwnedFd>,
    pid: Pid,
}

impl Family {
    pub(super) async fn open(pid_file: &Path) -> SandboxResult<Self> {
        let raw = tokio::fs::read_to_string(pid_file)
            .await
            .map_err(SandboxError::new)?;
        let pid = raw
            .trim()
            .parse::<i32>()
            .ok()
            .and_then(Pid::from_raw)
            .filter(|pid| pid.as_raw_nonzero().get() > 1)
            .ok_or_else(|| {
                SandboxError("Podman did not report a valid container init PID".into())
            })?;
        let fd = pidfd_open(pid, PidfdFlags::empty()).map_err(SandboxError::new)?;
        // OwnedFd keeps the descriptor alive for the entire registration.
        #[allow(deprecated)]
        let registration = AsyncFd::with_interest(fd, Interest::READABLE);
        registration
            .map(|fd| Self { fd, pid })
            .map_err(SandboxError::new)
    }

    /// Pin the bounded home before the harness starts. Holding this directory
    /// descriptor keeps the tmpfs readable after the namespace is killed.
    pub(super) async fn run_home(&self) -> SandboxResult<Folder> {
        let fd = self.fd.get_ref().try_clone().map_err(SandboxError::new)?;
        let pid = self.pid.as_raw_nonzero();
        tokio::task::spawn_blocking(move || {
            use rustix::event::{PollFd, PollFlags, Timespec, poll};
            let home =
                Folder::open_existing(&PathBuf::from(format!("/proc/{pid}/root/home/agent")))?;
            let mut watched = [PollFd::new(&fd, PollFlags::IN)];
            // If the pinned init died before the open, reject any reused PID's home.
            if poll(
                &mut watched,
                Some(&Timespec {
                    tv_sec: 0,
                    tv_nsec: 0,
                }),
            )? != 0
            {
                return Err(std::io::Error::other(
                    "run init exited before its home was pinned",
                ));
            }
            Ok(home)
        })
        .await
        .map_err(SandboxError::new)?
        .map_err(SandboxError::new)
    }

    pub(super) async fn terminate(&self) -> SandboxResult<()> {
        // Killing the init of this private PID namespace kills the entire
        // process family. The pidfd prevents signalling a reused PID.
        match pidfd_send_signal(self.fd.get_ref(), Signal::KILL) {
            Ok(()) | Err(rustix::io::Errno::SRCH) => {}
            Err(error) => return Err(SandboxError::new(error)),
        }
        // Linux marks PID init exited only after the namespace is drained.
        let _ = self.fd.readable().await.map_err(SandboxError::new)?;
        Ok(())
    }
}

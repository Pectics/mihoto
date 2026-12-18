use std::{
    fs::{File, OpenOptions},
    io,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::Path,
};

use anyhow::{ensure, Context, Result};

pub(crate) fn acquire() -> Result<File> {
    // All manager configurations refer to the same system service.
    let path = Path::new("/run/mihoto.lock");
    acquire_at(path).with_context(|| format!("failed to lock {}", path.display()))
}

fn acquire_at(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    ensure!(file.metadata()?.is_file(), "lock must be a regular file");

    loop {
        // SAFETY: the owned File keeps the descriptor open for the call and the lock lifetime.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
            // Keep the file in place so all contenders lock the same inode.
            return Ok(file);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, thread, time::Duration};

    #[test]
    fn a_separate_open_cannot_lock_until_the_guard_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mihoto.lock");
        let guard = acquire_at(&path).unwrap();
        let other = File::open(&path).unwrap();
        let lock = move |flags| {
            // SAFETY: other owns the descriptor across each call.
            if unsafe { libc::flock(other.as_raw_fd(), flags) } == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        };
        assert_eq!(
            lock(libc::LOCK_EX | libc::LOCK_NB).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(guard);

        // A parallel fork can hold a copy of the guard until exec. Let the kernel
        // wake the waiter when the last copy closes, with a deadline for leaks.
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || tx.send(lock(libc::LOCK_EX)).unwrap());
        rx.recv_timeout(Duration::from_secs(5))
            .expect("the second open should acquire the lock after the guard drops")
            .unwrap();
    }
}

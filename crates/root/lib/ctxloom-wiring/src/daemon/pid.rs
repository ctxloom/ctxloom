//! Signalling a process by its pid and asking whether it has exited: the
//! one path `daemon stop` and the supervisor take to end a daemon process
//! (owner ruling D14c: the pid is killed, the process's identity is not
//! verified).

/// Send `signal` (`-TERM`, `-KILL`) to the process `pid` with `kill`; why it
/// could not be sent otherwise (unix; elsewhere there is no `kill`).
pub(crate) fn signal(signal: &str, pid: u32) -> Result<(), String> {
    std::process::Command::new("kill")
        .args([signal, &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| e.to_string())
        .and_then(|status| {
            status
                .success()
                .then_some(())
                .ok_or_else(|| status.to_string())
        })
}

/// Whether the process `pid` has exited: `ps` knows none, or says it is a
/// zombie, which has exited and waits only for its parent to collect it.
pub(crate) fn exited(pid: u32) -> bool {
    std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .is_ok_and(|out| {
            let state = String::from_utf8_lossy(&out.stdout);
            state.trim().is_empty() || state.trim_start().starts_with('Z')
        })
}

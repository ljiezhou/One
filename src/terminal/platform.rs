use std::path::PathBuf;

/// Inspect the current working directory of a process by PID.
#[cfg(target_os = "macos")]
pub fn get_process_cwd(pid: u32) -> Option<PathBuf> {
    use std::ffi::CStr;
    use std::mem;

    unsafe {
        let mut info: libc::proc_vnodepathinfo = mem::zeroed();
        let size = mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
        let ret = libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            &mut info as *mut _ as *mut libc::c_void,
            size,
        );
        if ret <= 0 {
            return None;
        }
        let cstr = CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr() as *const libc::c_char);
        let s = cstr.to_str().ok()?;
        if s.is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn get_process_cwd(_pid: u32) -> Option<PathBuf> {
    None
}

/// Detect whether the shell process currently has an active child process running,
/// and return `(child_pid, process_name)` for status/title display.
#[cfg(target_os = "macos")]
pub fn get_active_child_process(shell_pid: u32) -> Option<(u32, String)> {
    use std::ffi::CStr;

    unsafe extern "C" {
        fn proc_listchildpids(
            ppid: libc::pid_t,
            buffer: *mut libc::c_void,
            buffersize: libc::c_int,
        ) -> libc::c_int;
        fn proc_name(
            pid: libc::c_int,
            buffer: *mut libc::c_void,
            buffersize: u32,
        ) -> libc::c_int;
    }

    let mut pids = [0 as libc::pid_t; 32];
    let count = unsafe {
        proc_listchildpids(
            shell_pid as libc::pid_t,
            pids.as_mut_ptr() as *mut libc::c_void,
            (pids.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int,
        )
    };
    if count <= 0 {
        return None;
    }

    // Pick the first live child PID (usually the foreground command running inside zsh/bash)
    let child_pid = pids[0] as u32;
    let mut name_buf = [0u8; 256];
    let len = unsafe {
        proc_name(
            child_pid as libc::c_int,
            name_buf.as_mut_ptr() as *mut libc::c_void,
            name_buf.len() as u32,
        )
    };
    let name = if len > 0 {
        CStr::from_bytes_until_nul(&name_buf)
            .ok()
            .and_then(|s| s.to_str().ok())
            .unwrap_or("running")
            .to_string()
    } else {
        "running".to_string()
    };

    Some((child_pid, name))
}

#[cfg(not(target_os = "macos"))]
pub fn get_active_child_process(_shell_pid: u32) -> Option<(u32, String)> {
    None
}

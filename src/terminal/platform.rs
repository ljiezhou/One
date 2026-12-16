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

/// Inspect open file descriptors of a live `agy` process to find its active
/// `~/.gemini/antigravity-cli/presence/<conversation_id>.lock` file and return `<conversation_id>`.
#[cfg(target_os = "macos")]
pub fn get_agy_conversation_id(agy_pid: u32) -> Option<String> {
    use std::ffi::CStr;
    use std::mem;

    const PROC_PIDFDVNODEPATHINFO: libc::c_int = 2;

    #[repr(C)]
    struct ProcFileInfo {
        fi_openflags: u32,
        fi_status: u32,
        fi_offset: libc::off_t,
        fi_type: i32,
        fi_guardflags: u32,
    }

    #[repr(C)]
    struct VnodeFdInfoWithPath {
        pfi: ProcFileInfo,
        pvip: libc::vnode_info_path,
    }

    unsafe {
        let needed = libc::proc_pidinfo(
            agy_pid as libc::c_int,
            libc::PROC_PIDLISTFDS,
            0,
            std::ptr::null_mut(),
            0,
        );
        if needed <= 0 {
            return None;
        }
        let fd_size = mem::size_of::<libc::proc_fdinfo>();
        let cap = (needed as usize / fd_size) + 16;
        let mut fds: Vec<libc::proc_fdinfo> = vec![mem::zeroed(); cap];
        let filled = libc::proc_pidinfo(
            agy_pid as libc::c_int,
            libc::PROC_PIDLISTFDS,
            0,
            fds.as_mut_ptr() as *mut libc::c_void,
            (fds.len() * fd_size) as libc::c_int,
        );
        if filled <= 0 {
            return None;
        }
        let count = filled as usize / fd_size;
        let vnode_info_size = mem::size_of::<VnodeFdInfoWithPath>() as libc::c_int;

        for fd_info in &fds[..count] {
            if fd_info.proc_fdtype != libc::PROX_FDTYPE_VNODE as u32 {
                continue;
            }
            let mut vnode_info: VnodeFdInfoWithPath = mem::zeroed();
            let ret = libc::proc_pidfdinfo(
                agy_pid as libc::c_int,
                fd_info.proc_fd,
                PROC_PIDFDVNODEPATHINFO,
                &mut vnode_info as *mut _ as *mut libc::c_void,
                vnode_info_size,
            );
            if ret <= 0 {
                continue;
            }
            let cstr = CStr::from_ptr(vnode_info.pvip.vip_path.as_ptr() as *const libc::c_char);
            let Ok(path_str) = cstr.to_str() else {
                continue;
            };
            if let Some(rest) = path_str.split("/antigravity-cli/presence/").nth(1) {
                if let Some(conv_id) = rest.strip_suffix(".lock") {
                    if !conv_id.is_empty() && !conv_id.contains('/') {
                        return Some(conv_id.to_string());
                    }
                }
            }
        }
        None
    }
}

#[cfg(not(target_os = "macos"))]
pub fn get_agy_conversation_id(_agy_pid: u32) -> Option<String> {
    None
}

/// Read the argv list of a live process on macOS via `sysctl(KERN_PROCARGS2)` (zero subprocesses).
/// Used e.g. to detect `codex resume <thread_id>`.
#[cfg(target_os = "macos")]
pub fn get_process_args(pid: u32) -> Option<Vec<String>> {
    use std::ptr;

    unsafe {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as libc::c_int];
        let mut size: libc::size_t = 0;
        if libc::sysctl(
            mib.as_mut_ptr(),
            3,
            ptr::null_mut(),
            &mut size,
            ptr::null_mut(),
            0,
        ) != 0
            || size < 8
        {
            return None;
        }
        let mut buf = vec![0u8; size];
        if libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr() as *mut libc::c_void,
            &mut size,
            ptr::null_mut(),
            0,
        ) != 0
            || size < 4
        {
            return None;
        }
        let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]).max(0) as usize;
        if argc == 0 {
            return None;
        }
        // Layout: [argc: i32][exec_path\0][\0...][argv[0]\0][argv[1]\0]...
        let mut pos = 4;
        while pos < size && buf[pos] != 0 {
            pos += 1;
        }
        while pos < size && buf[pos] == 0 {
            pos += 1;
        }
        let mut args = Vec::with_capacity(argc.min(16));
        while pos < size && args.len() < argc {
            let start = pos;
            while pos < size && buf[pos] != 0 {
                pos += 1;
            }
            if let Ok(s) = std::str::from_utf8(&buf[start..pos]) {
                args.push(s.to_string());
            }
            pos += 1;
        }
        if args.is_empty() {
            None
        } else {
            Some(args)
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn get_process_args(_pid: u32) -> Option<Vec<String>> {
    None
}

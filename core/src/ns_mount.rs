//! Makes the target apps, and only them, trust the proxy's certificate.
//!
//! Android reads its trusted certificates from a folder. Every app sees its own set of mounts, so a copy of
//! that folder with our certificate added can be mounted for one app without any other app seeing it.

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::fs::{self, File, Permissions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{chown, MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::ptr;

use crate::apps::{detect_api_level, running_pids};
use crate::ca::{read_ca_hash, APEX_CACERTS_DIR, SYSTEM_CACERTS_DIR};
use crate::config::{ca_dir, ca_stage_dir, data_dir};

pub const CACERTS_LABEL: &CStr = c"u:object_r:system_security_cacerts_file:s0";

/// Where Android 16 and newer keep the list of public certificate logs. YouTube asks Android to refuse
/// certificates that no log knows, and ours is in none. Without a list Android skips that check.
pub const LOG_LISTS_DIR: &str = "/data/misc/keychain/ct";

pub fn target_cacerts_dir(api_level: u32) -> &'static str {
    if api_level >= 34 || (api_level == 0 && Path::new(APEX_CACERTS_DIR).is_dir()) {
        APEX_CACERTS_DIR
    } else {
        SYSTEM_CACERTS_DIR
    }
}

/// Collects the system's certificates and ours in one folder, ready to be mounted.
pub fn prepare_ca_stage(api_level: u32) -> Result<usize, String> {
    let hash = read_ca_hash().ok_or("CA not initialized (missing ca.hash)")?;
    let ours = ca_dir().join(format!("{hash}.0"));
    prepare_ca_stage_with_dirs(Path::new(target_cacerts_dir(api_level)), &ours, &ca_stage_dir())
}

pub fn prepare_ca_stage_with_dirs(stock: &Path, ours: &Path, stage: &Path) -> Result<usize, String> {
    let copy = |from: &Path| {
        let name = from.file_name().unwrap_or_default().to_owned();
        let to = stage.join(&name);
        fs::write(&to, fs::read(from)?)?;
        fs::set_permissions(&to, Permissions::from_mode(0o644))?;
        io::Result::Ok(name)
    };
    let files = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten().map(|file| file.path());

    fs::create_dir_all(stage).map_err(|e| format!("mkdir {}: {e}", stage.display()))?;
    let _ = fs::set_permissions(stage, Permissions::from_mode(0o755));
    let mut names: HashSet<_> =
        files(stock).filter(|file| file.is_file()).filter_map(|file| copy(&file).ok()).collect();
    names.insert(copy(ours).map_err(|e| format!("copy {}: {e}", ours.display()))?);
    for old in files(stage).filter(|file| file.file_name().is_some_and(|name| !names.contains(name))) {
        let _ = fs::remove_file(old);
    }
    Ok(names.len())
}

pub fn ca_stage_ready(hash: &str) -> bool {
    !hash.is_empty() && ca_stage_dir().join(format!("{hash}.0")).is_file()
}

pub fn is_pid_ca_attached(pid: u32, api_level: u32, hash: &str) -> bool {
    !hash.is_empty() && Path::new(&format!("/proc/{pid}/root{}/{hash}.0", target_cacerts_dir(api_level))).is_file()
}

/// Whether an app whose files are at `root` finds a list of certificate logs.
pub fn shows_log_list(root: &Path) -> bool {
    let folder = root.join(LOG_LISTS_DIR.trim_start_matches('/'));
    fs::read_dir(folder).is_ok_and(|mut files| files.next().is_some())
}

fn trusts_proxy(pid: u32, api_level: u32, hash: &str) -> bool {
    is_pid_ca_attached(pid, api_level, hash) && !shows_log_list(Path::new(&format!("/proc/{pid}/root")))
}

/// Lets the running target apps trust the proxy. Entering an app's namespace needs a process of its own.
pub fn attach_ca_to_running_apps(uids: &[u32], api_level: u32, hash: &str) {
    let Ok(program) = std::env::current_exe() else { return };
    for pid in running_pids(uids).into_iter().filter(|&pid| !trusts_proxy(pid, api_level, hash)) {
        match Command::new(&program).args(["attach-ca", &pid.to_string()]).output() {
            Ok(output) if output.status.success() => {
                debug!("attached the certificate to process {pid}");
            }
            Ok(output) => {
                let error = String::from_utf8_lossy(&output.stderr);
                eprintln!("[depurate] attach-ca pid {pid} rc={:?}: {}", output.status.code(), error.trim());
            }
            Err(e) => eprintln!("[depurate] spawn attach-ca pid {pid}: {e}"),
        }
    }
}

/// Moves this process into the app's namespace, so it must have a single thread and end soon after.
/// Returns false when the app already has the certificate.
pub fn attach_ca_to_pid(pid: u32) -> Result<bool, String> {
    if pid <= 1 {
        return Err("refusing to attach CA to init/invalid PID".into());
    }
    let _lock = lock_attaching();
    let api_level = detect_api_level();
    let target = target_cacerts_dir(api_level);
    let hash = read_ca_hash().ok_or("CA not initialized (missing ca.hash)")?;

    let open = |pid| File::open(format!("/proc/{pid}/ns/mnt")).map_err(|e| format!("open namespace of {pid}: {e}"));
    let inode = |file: &File| file.metadata().map_or(0, |file| file.ino());
    let (app, system) = (open(pid)?, open(1)?);
    if !namespaces_are_distinct(inode(&app), inode(&system)) {
        return Err(format!("refusing CA injection: pid {pid} shares the mounts of the whole system"));
    }

    // Once inside, our own folder is out of reach.
    if !ca_stage_ready(&hash) {
        prepare_ca_stage(api_level)?;
    }
    let certs = load_staged_certs(&ca_stage_dir(), &hash)?;
    // SAFETY: the descriptor is open, and the call takes no pointers.
    if unsafe { libc::setns(app.as_raw_fd(), libc::CLONE_NEWNS) } != 0 {
        return Err(format!("setns(CLONE_NEWNS) pid {pid}: {}", io::Error::last_os_error()));
    }
    let mount_folder = |folder| {
        keep_mounts_inside(folder).map_err(|e| format!("refusing mount in pid {pid}: {e}"))?;
        mount(Some(c"tmpfs"), folder, 0, Some(c"mode=0755,size=8m"))
            .map_err(|e| format!("mount tmpfs on {folder} in pid {pid}: {e}"))
    };
    // Before the certificate, because the app remembers the list once it has read it.
    if shows_log_list(Path::new("/")) {
        mount_folder(LOG_LISTS_DIR)?;
    }
    if Path::new(target).join(format!("{hash}.0")).is_file() {
        return Ok(false);
    }

    mount_folder(target)?;
    fill(Path::new(target), &certs).map_err(|e| {
        // With only some of the certificates the app could not connect to anything.
        unmount(target);
        format!("write certificates in pid {pid}: {e}")
    })?;
    Ok(true)
}

fn lock_attaching() -> Option<File> {
    let file = File::options().create(true).write(true).truncate(false).open(data_dir().join("attach-ca.lock")).ok()?;
    let _ = file.set_permissions(Permissions::from_mode(0o600));
    file.lock().ok()?;
    Some(file)
}

pub fn namespaces_are_distinct(app: u64, system: u64) -> bool {
    app != 0 && system != 0 && app != system
}

/// Our certificate comes last, because it marks a finished folder.
pub fn load_staged_certs(stage: &Path, hash: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    let ours = format!("{hash}.0");
    let mut certs = Vec::new();
    for file in fs::read_dir(stage).map_err(|e| format!("read {}: {e}", stage.display()))?.flatten() {
        if let Ok(name) = file.file_name().into_string() {
            certs.push((name, fs::read(file.path()).map_err(|e| format!("read {}: {e}", file.path().display()))?));
        }
    }
    certs.sort_by_key(|(name, _)| *name == ours);
    match certs.last() {
        Some((name, _)) if *name == ours => Ok(certs),
        _ => Err(format!("{} lacks {ours}", stage.display())),
    }
}

fn fill(folder: &Path, certs: &[(String, Vec<u8>)]) -> io::Result<()> {
    const SYSTEM: u32 = 1000;
    const SHELL: u32 = 2000;
    for (name, content) in certs {
        let file = folder.join(name);
        fs::write(&file, content)?;
        fs::set_permissions(&file, Permissions::from_mode(0o644))?;
        let _ = chown(&file, Some(SYSTEM), Some(SYSTEM));
        let _ = set_selinux_label(&file, CACERTS_LABEL);
    }
    let _ = chown(folder, Some(0), Some(SHELL));
    let _ = set_selinux_label(folder, CACERTS_LABEL);
    Ok(())
}

pub fn set_selinux_label(path: &Path, label: &CStr) -> io::Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let label = label.to_bytes_with_nul();
    // SAFETY: both strings end with a zero, and the length is that of `label`.
    let result =
        unsafe { libc::lsetxattr(path.as_ptr(), c"security.selinux".as_ptr(), label.as_ptr().cast(), label.len(), 0) };
    check(result)
}

/// What an app has mounted at a place.
#[derive(Debug, PartialEq, Eq)]
pub struct Mount {
    pub path: String,
    /// Whatever is mounted inside also appears in the rest of the system.
    pub is_shared: bool,
}

/// Finds the mount that holds `target` in the text of a `mountinfo` file.
pub fn containing_mount(mountinfo: &str, target: &str) -> Option<Mount> {
    let read = |line: &str| {
        let (fields, _) = line.split_once(" - ")?;
        let path = fields.split_whitespace().nth(4)?.replace("\\040", " ");
        Some(Mount { path, is_shared: fields.contains(" shared:") })
    };
    let holds = |mount: &Mount| Path::new(target).starts_with(&mount.path);
    // Of several mounts at one place the last one is on top.
    mountinfo.lines().filter_map(read).filter(holds).max_by_key(|mount| mount.path.len())
}

/// Makes sure that what is mounted at `target` from now on stays inside this app.
fn keep_mounts_inside(target: &str) -> Result<(), String> {
    let current = || {
        let mounts = fs::read_to_string("/proc/self/mountinfo").map_err(|e| format!("read the mounts: {e}"))?;
        containing_mount(&mounts, target).ok_or_else(|| format!("nothing is mounted at {target}"))
    };
    let found = current()?;
    if found.is_shared {
        let isolate = |flag| mount(None, &found.path, flag, None).is_ok();
        let _ = isolate(libc::MS_SLAVE) || isolate(libc::MS_PRIVATE);
        if current()?.is_shared {
            return Err(format!("{} remains shared with the system", found.path));
        }
    }
    Ok(())
}

fn mount(kind: Option<&CStr>, target: &str, flags: libc::c_ulong, options: Option<&CStr>) -> io::Result<()> {
    let target = CString::new(target)?;
    let kind = kind.map_or(ptr::null(), CStr::as_ptr);
    let options = options.map_or(ptr::null(), CStr::as_ptr);
    // SAFETY: every pointer is null or a string that lives until the call returns.
    check(unsafe { libc::mount(kind, target.as_ptr(), kind, flags, options.cast()) })
}

fn unmount(target: &str) {
    if let Ok(target) = CString::new(target) {
        // SAFETY: the path is a valid string.
        unsafe { libc::umount2(target.as_ptr(), libc::MNT_DETACH) };
    }
}

fn check(result: libc::c_int) -> io::Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

//! The apps being filtered: which users have them installed, and which processes they run.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::config::{Config, PKG_YOUTUBE, PKG_YOUTUBE_MUSIC};

/// Every Android user gets their own range of app IDs.
const UIDS_PER_USER: u32 = 100_000;

type UidsByPackage = BTreeMap<String, BTreeSet<u32>>;

#[derive(Debug, Clone, Serialize)]
pub struct TargetStatus {
    pub key: String,
    pub package: String,
    pub enabled: bool,
    pub installed: bool,
    pub uids: Vec<u32>,
}

pub fn detect_api_level() -> u32 {
    let level = command_output("getprop", &["ro.build.version.sdk"]);
    level.and_then(|text| text.trim().parse().ok()).unwrap_or(0)
}

/// Finds the app IDs of packages, in the main and work profiles.
pub fn discover_package_uids(packages: &[String]) -> UidsByPackage {
    let mut found: UidsByPackage = packages.iter().map(|package| (package.clone(), BTreeSet::new())).collect();
    let users = android_users();
    if let Ok(list) = fs::read_to_string("/data/system/packages.list") {
        for line in list.lines() {
            let mut words = line.split_whitespace();
            let (Some(package), Some(app_id)) = (words.next(), words.next().and_then(|id| id.parse::<u32>().ok()))
            else {
                continue;
            };
            let Some(uids) = found.get_mut(package) else { continue };
            let installed = users.iter().filter(|user| Path::new(&format!("/data/user/{user}/{package}")).exists());
            uids.extend(installed.map(|user| user * UIDS_PER_USER + app_id));
            if uids.is_empty() {
                uids.insert(app_id);
            }
        }
        return found;
    }
    for user in users {
        let args = ["list", "packages", "-U", "--user", &user.to_string()];
        parse_pm_uid_output(&command_output("pm", &args).unwrap_or_default(), &mut found);
    }
    if found.values().all(BTreeSet::is_empty) {
        parse_pm_uid_output(&command_output("pm", &["list", "packages", "-U"]).unwrap_or_default(), &mut found);
    }
    found
}

fn android_users() -> Vec<u32> {
    let dirs = fs::read_dir("/data/user").into_iter().flatten().flatten();
    let users: Vec<u32> = dirs.filter_map(|dir| dir.file_name().to_str()?.parse().ok()).collect();
    if users.is_empty() {
        vec![0]
    } else {
        users
    }
}

/// Reads lines like `package:com.example uid:10123,1010123`.
pub fn parse_pm_uid_output(output: &str, found: &mut UidsByPackage) {
    for line in output.lines() {
        let Some(rest) = line.trim().strip_prefix("package:") else { continue };
        let mut words = rest.split_whitespace();
        let Some(uids) = words.next().and_then(|package| found.get_mut(package)) else { continue };
        let lists = words.filter_map(|word| word.strip_prefix("uid:"));
        uids.extend(lists.flat_map(|list| list.split(',')).filter_map(|uid| uid.trim().parse::<u32>().ok()));
    }
}

/// YouTube, YouTube Music and the packages the user added, whether or not they are turned on.
pub fn target_statuses(cfg: &Config) -> Vec<TargetStatus> {
    let enabled = cfg.enabled_packages();
    let mut packages = vec![PKG_YOUTUBE.to_owned(), PKG_YOUTUBE_MUSIC.to_owned()];
    packages.extend(enabled.iter().filter(|package| *package != PKG_YOUTUBE && *package != PKG_YOUTUBE_MUSIC).cloned());
    let mut found = discover_package_uids(&packages);
    let describe = |package: String| {
        let uids: Vec<u32> = found.remove(&package).unwrap_or_default().into_iter().collect();
        let key = match package.as_str() {
            PKG_YOUTUBE => "youtube",
            PKG_YOUTUBE_MUSIC => "youtube_music",
            other => other,
        };
        TargetStatus {
            key: key.to_owned(),
            enabled: enabled.contains(&package),
            installed: !uids.is_empty(),
            uids,
            package,
        }
    };
    packages.into_iter().map(describe).collect()
}

/// The app IDs whose traffic is filtered.
pub fn enabled_uids(cfg: &Config) -> Vec<u32> {
    let uids: BTreeSet<u32> = discover_package_uids(&cfg.enabled_packages()).into_values().flatten().collect();
    uids.into_iter().collect()
}

pub fn running_pids(uids: &[u32]) -> Vec<u32> {
    if uids.is_empty() {
        return Vec::new();
    }
    let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
    // The owner of a process folder is the app itself. Asking for it is far faster than reading a file.
    let is_target = |process: &fs::DirEntry| process.metadata().is_ok_and(|folder| uids.contains(&folder.uid()));
    let mut pids: Vec<u32> = processes
        .filter_map(|process| Some((process.file_name().to_str()?.parse().ok()?, process)))
        .filter(|(pid, process)| *pid > 1 && is_target(process))
        .map(|(pid, _)| pid)
        .collect();
    pids.sort_unstable();
    pids
}

pub fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok().filter(|output| output.status.success())?;
    String::from_utf8(output.stdout).ok()
}

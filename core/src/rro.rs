//! The apps' colors and sizes, changed with fabricated overlays that Android itself manages.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::apps::{command_output, detect_api_level, discover_package_uids};
use crate::config::{Config, ThemeConfig, PKG_YOUTUBE, PKG_YOUTUBE_MUSIC};

/// Android's code for a color. From Android 14 on, overlays made by a command cannot hold sizes.
const COLOR: &str = "0x1c";
const OVERLAY_ID: &str = "com.android.shell:depurate_";
const OVERLAY_FILE: &str = "com.android.shell-depurate_";
const OVERLAY_FOLDER: &str = "/data/resource-cache";

// Checked with YouTube 21.50. The color of the Subscribe button is shared with text, so it is left out.
const BACKGROUNDS: &[&str] = &[
    "yt_ref_color_constants_default_grey5",
    "yt_ref_color_constants_default_grey10",
    "yt_ref_color_constants_default_grey20",
    "yt_ref_color_constants_colors_mainstage_grey1",
    "yt_ref_color_constants_colors_mainstage_grey5",
    "yt_ref_color_constants_colors_mainstage_grey10",
    "yt_ref_color_constants_colors_mainstage_grey20",
    "yt_ref_color_constants_colors_mainstage_grey25",
    "yt_sys_color_baseline_mobile_dark_default_raised_background",
    "yt_sys_color_baseline_dark_default_menu_background",
    "yt_sys_color_baseline_dark_static_black",
    "yt_sys_color_baseline_dark_overlay_solid_background_inverse",
    "yt_status_bar_background_dark",
    "material_grey_850",
    "yt_black0",
    "yt_black1",
    "yt_black2",
    "yt_black3",
    "yt_black4",
    "background_dark",
    "background_material_dark",
    "background_floating_material_dark",
    // YouTube Music's own: the page, and the bars at the bottom.
    "ytm_color_black",
    "ytm_color_grey_12",
];
const SURFACES: &[&str] = &["yt_chip_background_dark"];
const SEEK_BAR: &[&str] = &[
    "inline_time_bar_played_not_highlighted_color",
    "inline_time_bar_colorized_bar_played_color_dark",
    "inline_time_bar_live_seekable_range",
    "reel_time_bar_played_color",
    "yt_youtube_red",
    "yt_youtube_red_cairo",
    "yt_ref_color_constants_baseline_red_youtube_red",
    "yt_youtube_magenta",
];
const PLAYER_BUTTONS: &[&str] =
    &["yt_black_pure_opacity30", "yt_ref_color_constants_baseline_transparent_black_pure_alpha30"];

const TRANSPARENT: &str = "0x00000000";

/// Resources that all get the same color.
pub struct Group {
    name: &'static str,
    resources: &'static [&'static str],
    color: String,
}

#[derive(Debug, PartialEq)]
pub struct Overlay {
    pub name: String,
    pub resource: String,
    pub color: String,
}

#[derive(Debug, Serialize)]
pub struct RroApplyResult {
    pub ok: bool,
    pub supported: bool,
    pub mode: String,
    pub overlays_applied: usize,
    pub targets: Vec<&'static str>,
    pub detail: String,
}

pub fn is_rro_supported(api_level: u32) -> bool {
    api_level >= 31
}

/// What the theme changes, or nothing for the stock look. `system_color` looks up one of Android's colors.
pub fn theme_groups(theme: &ThemeConfig, system_color: impl Fn(&str) -> Option<String>) -> Result<Vec<Group>, String> {
    // Android refuses overlays that refer to its dynamic colors, so they hold the colors themselves.
    let system = |name, fallback: &str| system_color(name).unwrap_or_else(|| fallback.into());
    let palette = match theme.mode.as_str() {
        "stock" => None,
        "amoled" => Some(("0xff000000".into(), "0xff121212".into())),
        "material_you" => {
            Some((system("system_neutral1_900", "0xff1c1b1f"), system("system_neutral1_800", "0xff2b2930")))
        }
        "custom" => Some((parse_hex_color(&theme.custom_bg)?, parse_hex_color(&theme.custom_surface)?)),
        other => return Err(format!("unknown theme mode: {other}")),
    };

    let mut groups = Vec::new();
    let mut change = |name, resources, color| groups.push(Group { name, resources, color });
    if let Some((background, surface)) = palette {
        change("bg", BACKGROUNDS, background);
        change("surf", SURFACES, surface);
    }
    if !theme.seekbar_color.trim().is_empty() {
        change("seek", SEEK_BAR, parse_hex_color(&theme.seekbar_color)?);
    }
    if theme.hide_player_button_bg {
        change("pbtn", PLAYER_BUTTONS, TRANSPARENT.into());
    }
    Ok(groups)
}

pub fn overlays(groups: &[Group], package: &str, tag: &str) -> Vec<Overlay> {
    let in_group = |group: &Group| {
        let overlay = |(i, resource): (usize, &&str)| Overlay {
            name: format!("depurate_{tag}_{}_{i}", group.name),
            resource: format!("{package}:color/{resource}"),
            color: group.color.clone(),
        };
        group.resources.iter().enumerate().map(overlay).collect::<Vec<_>>()
    };
    groups.iter().flat_map(in_group).collect()
}

/// Turns `#RRGGBB` or `#AARRGGBB` into the form Android expects.
pub fn parse_hex_color(input: &str) -> Result<String, String> {
    let hex = input.trim().trim_start_matches('#').trim_start_matches("0x").trim_start_matches("0X");
    let is_hex = hex.bytes().all(|digit| digit.is_ascii_hexdigit());
    match hex.len() {
        6 if is_hex => Ok(format!("0xff{}", hex.to_ascii_lowercase())),
        8 if is_hex => Ok(format!("0x{}", hex.to_ascii_lowercase())),
        _ => Err(format!("expected a color like #RRGGBB or #AARRGGBB, got: {input}")),
    }
}

pub fn apply_theme(cfg: &Config) -> RroApplyResult {
    let mode = cfg.theme.mode.clone();
    let mut result = RroApplyResult {
        ok: false,
        supported: true,
        mode,
        overlays_applied: 0,
        targets: Vec::new(),
        detail: String::new(),
    };
    let api_level = detect_api_level();
    if !is_rro_supported(api_level) {
        let detail = format!("Fabricated RRO requires Android 12+ (API 31+); detected API {api_level}");
        return RroApplyResult { supported: false, detail, ..result };
    }

    clear_depurate_overlays();
    let groups = match theme_groups(&cfg.theme, system_color) {
        Ok(groups) => groups,
        Err(detail) => return RroApplyResult { detail, ..result },
    };
    if groups.is_empty() {
        let detail = "Disabled all Depurate fabricated overlays (stock theme restored)".into();
        return RroApplyResult { ok: true, detail, ..result };
    }
    for (package, tag) in installed_targets(cfg) {
        let applied = overlays(&groups, package, tag).iter().filter(|overlay| enable(package, overlay)).count();
        if applied > 0 {
            result.overlays_applied += applied;
            result.targets.push(package);
        }
    }
    delete_unused_overlay_files();
    result.ok = result.overlays_applied > 0;
    result.detail = if result.ok {
        format!("Applied {} fabricated RRO overlay(s) for mode '{}'", result.overlays_applied, result.mode)
    } else {
        "No target packages accepted fabricated RRO overlays".into()
    };
    result
}

/// Whether the theme is still in place. Updating an app removes its overlays.
pub fn is_theme_intact(cfg: &Config) -> bool {
    let groups = theme_groups(&cfg.theme, |_| None).unwrap_or_default();
    if groups.is_empty() {
        return true;
    }
    let targets = installed_targets(cfg);
    let all = targets.iter().flat_map(|(package, tag)| overlays(&groups, package, tag));
    let names: HashSet<String> = all.map(|overlay| overlay.name).collect();
    names.is_empty() || command_output("cmd", &["overlay", "list"]).is_some_and(|list| are_enabled(&list, &names))
}

/// Resources that this version of the app lacks never get an overlay, so missing ones are fine.
pub fn are_enabled(list: &str, names: &HashSet<String>) -> bool {
    let count = |state| {
        let ids = list.lines().filter_map(|line| line.trim().strip_prefix(state));
        ids.filter(|id| id.split_once(':').is_some_and(|(_, name)| names.contains(name))).count()
    };
    count("[x]") > 0 && count("[ ]") == 0
}

pub fn clear_depurate_overlays() -> usize {
    let Some(list) = command_output("cmd", &["overlay", "list"]) else { return 0 };
    let enabled = list.lines().filter_map(|line| line.trim().strip_prefix("[x]")).map(str::trim);
    let ours: Vec<&str> = enabled.filter(|id| id.starts_with(OVERLAY_ID)).collect();
    for id in &ours {
        switch("disable", id);
    }
    delete_unused_overlay_files();
    ours.len()
}

fn installed_targets(cfg: &Config) -> Vec<(&'static str, &'static str)> {
    let mut targets = vec![(PKG_YOUTUBE, "yt"), (PKG_YOUTUBE_MUSIC, "ytm")];
    let enabled = cfg.enabled_packages();
    let installed = discover_package_uids(&enabled);
    targets.retain(|(package, _)| installed.get(*package).is_some_and(|uids| !uids.is_empty()));
    targets
}

fn system_color(name: &str) -> Option<String> {
    let resource = format!("android:color/{name}");
    parse_looked_up_color(&command_output("cmd", &["overlay", "lookup", "android", &resource])?)
}

pub fn parse_looked_up_color(output: &str) -> Option<String> {
    let mut words = output.lines().rev().flat_map(str::split_whitespace);
    words.find_map(|word| parse_hex_color(word.trim_matches([',', ';', ')'])).ok())
}

fn enable(package: &str, overlay: &Overlay) -> bool {
    let Overlay { name, resource, color } = overlay;
    run(&["overlay", "fabricate", "--target", package, "--name", name, resource, COLOR, color])
        && switch("enable", &format!("com.android.shell:{name}"))
}

fn switch(action: &str, id: &str) -> bool {
    run(&["overlay", action, "--user", "current", id]) || run(&["overlay", action, id])
}

fn run(args: &[&str]) -> bool {
    let status = Command::new("cmd").args(args).stdout(Stdio::null()).stderr(Stdio::null()).status();
    status.is_ok_and(|status| status.success())
}

/// Android keeps the file of every overlay it ever made. They would pile up.
fn delete_unused_overlay_files() {
    if let Some(dump) = command_output("cmd", &["overlay", "dump"]) {
        delete_overlay_files_except(&overlay_files_in_use(&dump), Path::new(OVERLAY_FOLDER));
    }
}

fn is_our_file(name: &str) -> bool {
    name.starts_with(OVERLAY_FILE) && name.ends_with(".frro")
}

pub fn overlay_files_in_use(dump: &str) -> HashSet<String> {
    let paths = dump.lines().filter_map(|line| line.trim().strip_prefix("mBaseCodePath")?.split_once(':'));
    let names = paths.filter_map(|(_, path)| path.trim().rsplit('/').next());
    names.filter(|name| is_our_file(name)).map(String::from).collect()
}

/// Every overlay file has an index next to it, named after the whole path: `data@resource-cache@NAME@idmap`.
pub fn delete_overlay_files_except(in_use: &HashSet<String>, folder: &Path) -> usize {
    let is_unused = |file: &fs::DirEntry| {
        let file = file.file_name();
        let name = file.to_str().unwrap_or_default();
        let name = name.strip_suffix("@idmap").and_then(|path| path.rsplit('@').next()).unwrap_or(name);
        is_our_file(name) && !in_use.contains(name)
    };
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    files.filter(is_unused).filter(|file| fs::remove_file(file.path()).is_ok()).count()
}

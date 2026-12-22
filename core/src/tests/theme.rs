use super::support::*;
use crate::rro::*;

fn specs(change: impl FnOnce(&mut Config)) -> Vec<Overlay> {
    let mut cfg = Config::default();
    change(&mut cfg);
    overlays(&theme_groups(&cfg.theme, |_| None).unwrap(), YOUTUBE, "yt")
}

fn value_of<'a>(specs: &'a [Overlay], resource: &str) -> Option<&'a str> {
    let found = specs.iter().find(|spec| spec.resource == format!("{YOUTUBE}:{resource}"))?;
    Some(&found.color)
}

#[test]
fn colors_use_androids_format() {
    assert_eq!(parse_hex_color("#000000").unwrap(), "0xff000000");
    assert_eq!(parse_hex_color("121212").unwrap(), "0xff121212");
    assert_eq!(parse_looked_up_color("#ff181b25\n").as_deref(), Some("0xff181b25"));
    assert_eq!(parse_looked_up_color("0xff2d303a").as_deref(), Some("0xff2d303a"));
    assert_eq!(parse_looked_up_color("Error: not found"), None);
}

#[test]
fn theme_replaces_the_apps_resources() {
    let amoled = specs(|cfg| {
        cfg.theme.mode = "amoled".into();
        cfg.theme.seekbar_color = "#00bfa5".into();
    });
    // 24 backgrounds, 1 surface and 8 seek bar colors.
    assert_eq!(amoled.len(), 33);
    let music = ["ytm_color_black", "ytm_color_grey_12"];
    for name in ["yt_sys_color_baseline_dark_default_menu_background"].iter().chain(&music) {
        assert_eq!(value_of(&amoled, &format!("color/{name}")), Some("0xff000000"), "{name}");
    }
    // The bar runs from the second color to the third in new versions of YouTube.
    let red = "color/yt_ref_color_constants_baseline_red_youtube_red";
    for name in ["color/inline_time_bar_played_not_highlighted_color", red, "color/yt_youtube_magenta"] {
        assert_eq!(value_of(&amoled, name), Some("0xff00bfa5"), "{name}");
    }
    let shared = "yt_sys_color_baseline_dark_inverted_background";
    assert!(amoled.iter().all(|spec| !spec.resource.contains(shared)), "text depends on this one");

    let material_you = specs(|cfg| cfg.theme.mode = "material_you".into());
    assert_eq!(material_you.len(), 25);
    // Android refuses overlays that refer to its dynamic colors, so they hold the colors themselves.
    assert!(material_you.iter().all(|spec| spec.color.starts_with("0x")));

    let transparent = specs(|cfg| cfg.theme.hide_player_button_bg = true);
    let buttons = value_of(&transparent, "color/yt_ref_color_constants_baseline_transparent_black_pure_alpha30");
    assert_eq!(buttons, Some("0x00000000"));
}

/// Updating an app removes its overlays. Resources that this version of the app lacks are no problem.
#[test]
fn lost_overlays_are_noticed() {
    let expected = specs(|cfg| cfg.theme.mode = "material_you".into()).into_iter().map(|spec| spec.name).collect();
    let is_healthy = |states: [&str; 4]| {
        let names = ["yt_bg_0", "yt_bg_2", "yt_seek_0", "yt_surf_0"];
        let lines =
            states.iter().zip(names).map(|(state, name)| format!("{state} com.android.shell:depurate_{name}\n"));
        are_enabled(&lines.collect::<String>(), &expected)
    };
    assert!(is_healthy(["[x]", "---", "[ ]", "[x]"]), "the seek bar color is not in use");
    assert!(!is_healthy(["[ ]", "---", "[ ]", "[x]"]));
    assert!(!are_enabled("com.google.android.youtube\n", &expected));
}

#[test]
fn only_our_old_overlay_files_are_deleted() {
    let entry = |name: &str, file: &str| {
        let path = format!("/data/resource-cache/com.android.shell-{name}-{file}.frro");
        format!("com.android.shell:{name}:0 {{\n  mBaseCodePath..........: {path}\n}}\n")
    };
    let in_use = overlay_files_in_use(&(entry("depurate_yt_bg_0", "Isqr") + &entry("other_mod", "AAAA")));
    assert_eq!(in_use.iter().collect::<Vec<_>>(), ["com.android.shell-depurate_yt_bg_0-Isqr.frro"]);

    let dir = temp_test_dir("frro_prune");
    let index = |file: &str| format!("data@resource-cache@{file}@idmap");
    let [used, old, foreign] = ["depurate_yt_bg_0-Isqr", "depurate_yt_bg_0-OLD1", "other_mod-AAAA"]
        .map(|name| format!("com.android.shell-{name}.frro"));
    for name in [&used, &index(&used), &old, &index(&old), &foreign] {
        fs::write(dir.join(name), "x").unwrap();
    }
    assert_eq!(delete_overlay_files_except(&in_use, &dir), 2);
    assert!([&used, &index(&used), &foreign].iter().all(|name| dir.join(name).exists()));
}

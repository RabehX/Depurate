use super::support::*;
use crate::ca::*;
use crate::ns_mount::*;
use crate::x509::{date, Certificate};

const DAY: i64 = 86_400;

fn now() -> i64 {
    epoch().as_secs() as i64
}

/// Checks our own certificate code against the one everybody uses.
fn openssl(args: &[&dyn AsRef<std::ffi::OsStr>]) -> String {
    let output =
        Command::new("openssl").args(args.iter().map(|arg| arg.as_ref())).output().expect("openssl is installed");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn leaf_expiry(info: &CaBundleInfo) -> String {
    let pem = fs::read(&info.leaf_cert_path).unwrap();
    let cert = rustls_pemfile::certs(&mut &pem[..]).next().unwrap().unwrap();
    Certificate::read(&cert).unwrap().expires
}

#[test]
fn certificates_satisfy_openssl() {
    let dir = temp_test_dir("ca");
    let info = init_ca_in(&dir, true).unwrap();
    let (ca, leaf) = (&info.ca_cert_path, &info.leaf_cert_path);

    assert!(fs::read_to_string(&info.ca_hashed_path).unwrap().starts_with("-----BEGIN CERTIFICATE-----\n"));
    assert_eq!((mode(&info.ca_key_path), mode(&info.leaf_key_path), mode(&dir)), (0o600, 0o600, 0o700));

    assert_eq!(openssl(&[&"x509", &"-in", ca, &"-noout", &"-subject_hash_old"]), info.hash);
    openssl(&[&"verify", &"-CAfile", ca, leaf]);
    let text = openssl(&[&"x509", &"-in", ca, &"-noout", &"-text"]);
    assert!(text.contains("CA:TRUE") && text.contains("pathlen:0"), "it cannot create further authorities");
    let text = openssl(&[&"x509", &"-in", leaf, &"-noout", &"-text"]);
    for name in ["youtubei.googleapis.com", "*.googlevideo.com", "www.youtube.com", "s.youtube.com"] {
        assert!(text.contains(&format!("DNS:{name}")), "{name}");
    }
    assert!(text.contains("TLS Web Server Authentication"));
    assert!(!text.contains("DNS:*.googleapis.com"), "it must not cover other Google services");
}

#[test]
fn renewing_the_leaf_keeps_the_trusted_certificate() {
    let dir = temp_test_dir("ca_renew");
    let info = init_ca_in(&dir, true).unwrap();
    let (ca, leaf) = (fs::read(&info.ca_cert_path).unwrap(), fs::read(&info.leaf_cert_path).unwrap());
    assert!(leaf_expiry(&info) > date(now() + 330 * DAY));
    assert!(!leaf_needs_renewal(&info, now()));
    assert!(leaf_needs_renewal(&info, now() + 345 * DAY));
    init_ca_in(&dir, false).unwrap();
    assert_eq!(fs::read(&info.leaf_cert_path).unwrap(), leaf, "nothing to do yet");

    let names = ["youtubei.googleapis.com"];
    let (cert, key) = self_signed(&names, now() - 360 * DAY..now() + 5 * DAY);
    fs::write(&info.leaf_cert_path, cert).unwrap();
    fs::write(&info.leaf_key_path, key).unwrap();
    assert_eq!(init_ca_in(&dir, false).unwrap().hash, info.hash);
    assert_eq!(fs::read(&info.ca_cert_path).unwrap(), ca);
    assert!(leaf_expiry(&info) > date(now() + 330 * DAY));
    openssl(&[&"verify", &"-CAfile", &info.ca_cert_path, &info.leaf_cert_path]);
}

#[test]
fn damaged_leaf_key_is_replaced() {
    let dir = temp_test_dir("ca_mismatch");
    let info = init_ca_in(&dir, true).unwrap();
    let load = || tls_acceptor(&info.leaf_cert_path, &info.leaf_key_path);
    let (_, other_key) = self_signed(&["x"], now()..now() + DAY);
    let own_key = fs::read_to_string(&info.leaf_key_path).unwrap();
    for broken in [&other_key, &own_key[..40], ""] {
        fs::write(&info.leaf_key_path, broken).unwrap();
        assert!(load().is_err());
        assert_eq!(init_ca_in(&dir, false).unwrap().hash, info.hash);
        assert!(load().is_ok());
    }
}

/// Without this the daemon could never start again.
#[test]
fn damaged_authority_is_replaced() {
    let dir = temp_test_dir("ca_damaged");
    let info = init_ca_in(&dir, true).unwrap();
    let (_, other_key) = self_signed(&["x"], now()..now() + DAY);
    for (file, content) in [("ca.key", ""), ("ca.key", &other_key), ("ca.crt", "x"), ("ca.hash", "")] {
        fs::write(dir.join(file), content).unwrap();
        // Any damage to the leaf makes the authority's key necessary.
        fs::write(&info.leaf_key_path, "").unwrap();
        let new = init_ca_in(&dir, false).unwrap_or_else(|e| panic!("{file}: {e}"));
        openssl(&[&"verify", &"-CAfile", &new.ca_cert_path, &new.leaf_cert_path]);
        assert!(tls_acceptor(&new.leaf_cert_path, &new.leaf_key_path).is_ok());
    }
}

#[test]
fn certificate_dates_are_read() {
    for (time, text) in [(0, "19700101000000Z"), (951_782_400, "20000229000000Z"), (1_830_297_599, "20271231235959Z")] {
        assert_eq!(date(time), text);
    }
    // Certificates write years from 2050 on in another way.
    for expires in [1_830_297_599, 2_556_144_000] {
        let (pem, _) = self_signed(&["x"], 0..expires);
        let cert = rustls_pemfile::certs(&mut pem.as_bytes()).next().unwrap().unwrap();
        assert_eq!(Certificate::read(&cert).unwrap().expires, date(expires));
        assert!((0..cert.len()).all(|end| Certificate::read(&cert[..end]).is_none()), "cut off");
    }
}

#[test]
fn certificate_folder_holds_the_stock_ones_and_ours() {
    let dir = temp_test_dir("ns_stage");
    let (stock, stage, ours) = (dir.join("stock"), dir.join("stage"), dir.join("145f0de4.0"));
    fs::create_dir_all(&stock).unwrap();
    fs::create_dir_all(&stage).unwrap();
    for name in ["aaaa1111.0", "bbbb2222.0"] {
        fs::write(stock.join(name), name).unwrap();
    }
    fs::write(&ours, "ours").unwrap();
    fs::write(stage.join("stale999.0"), "old").unwrap();
    assert_eq!(prepare_ca_stage_with_dirs(&stock, &ours, &stage).unwrap(), 3);
    let names: BTreeSet<_> = fs::read_dir(&stage).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(names, ["145f0de4.0", "aaaa1111.0", "bbbb2222.0"].map(Into::into).into());

    // Android only labels files on its own file systems.
    if let Err(e) = set_selinux_label(&stage.join("145f0de4.0"), CACERTS_LABEL) {
        let refused = [libc::EOPNOTSUPP, libc::EPERM, libc::EACCES, libc::EINVAL].map(Some);
        assert!(refused.contains(&e.raw_os_error()), "{e}");
    }
}

/// Our certificate marks a finished folder, so it must be the last one written.
#[test]
fn our_certificate_is_written_last() {
    let stage = temp_test_dir("sentinel_order");
    for name in ["00000001.0", "5ad8a5d6.0", "ffffffff.0"] {
        fs::write(stage.join(name), name).unwrap();
    }
    let loaded = load_staged_certs(&stage, "00000001").unwrap();
    assert_eq!(loaded.len(), 3);
    assert_eq!(loaded.last().unwrap().0, "00000001.0");
}

#[test]
fn certificates_are_only_mounted_inside_an_app() {
    let system = 4_026_531_840;
    assert!(namespaces_are_distinct(4_026_532_999, system));
    assert!(!namespaces_are_distinct(system, system) && !namespaces_are_distinct(0, system));

    let mounts = "22 1 0:20 / / rw,relatime shared:1 - rootfs rootfs rw
55 22 7:3 / /apex/com.android.conscrypt ro,nodev shared:12 - ext4 /dev/loop3 ro
61 22 253:1 / /data rw,nosuid - f2fs /dev/block/dm-1 rw\n";
    let mount_of = |path| containing_mount(mounts, path).map(|mount| (mount.path, mount.is_shared)).unwrap();
    assert_eq!(mount_of("/apex/com.android.conscrypt/cacerts"), ("/apex/com.android.conscrypt".into(), true));
    assert_eq!(mount_of("/apex/com.android.conscrypt2"), ("/".into(), true));
    assert_eq!(mount_of("/data/adb"), ("/data".into(), false));
}

/// With a recent list of public certificate logs on the phone, YouTube refuses every certificate that is not in one.
#[test]
fn the_list_of_certificate_logs_is_noticed_until_it_is_hidden() {
    let root = temp_test_dir("log_list");
    assert!(!shows_log_list(&root), "phones without the list need nothing");

    let folder = root.join(LOG_LISTS_DIR.trim_start_matches('/'));
    fs::create_dir_all(&folder).unwrap();
    assert!(!shows_log_list(&root), "an empty folder is what the app sees afterwards");

    // Android changes the format now and then, and each format has a folder of its own.
    fs::create_dir_all(folder.join("v3/current")).unwrap();
    assert!(shows_log_list(&root));
}

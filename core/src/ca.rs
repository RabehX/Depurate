//! The certificates that let the proxy answer for YouTube's servers. They are made on the device, and
//! their keys never leave it.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use ring::signature::{EcdsaKeyPair, KeyPair};
use rustls::pki_types::CertificateDer;

use crate::clock::epoch;
use crate::config::{ca_dir, data_dir};
use crate::files::{make_private_dir, save};
use crate::proto::contains_bytes;
use crate::x509::{
    authority_extensions, date, name, new_key, read_key, server_extensions, to_pem, Certificate, Request,
};

pub const APEX_CACERTS_DIR: &str = "/apex/com.android.conscrypt/cacerts";
pub const SYSTEM_CACERTS_DIR: &str = "/system/etc/security/cacerts";
const DAY: i64 = 86_400;
const ORGANIZATION: &str = "Depurate Local";

const HOSTS: &[&str] = &[
    "youtubei.googleapis.com",
    "*.googlevideo.com",
    "www.youtube.com",
    "s.youtube.com",
    "youtube.com",
    "music.youtube.com",
];

/// Where the certificates are. The apps trust the first one, and it signs the leaf that the proxy shows them.
#[derive(Debug, Clone)]
pub struct CaBundleInfo {
    /// Android looks a certificate up by this hash of its name.
    pub hash: String,
    pub ca_cert_path: PathBuf,
    pub ca_key_path: PathBuf,
    pub ca_hashed_path: PathBuf,
    pub leaf_cert_path: PathBuf,
    pub leaf_key_path: PathBuf,
}

impl CaBundleInfo {
    fn in_folder(dir: &Path, hash: String) -> Self {
        Self {
            ca_cert_path: dir.join("ca.crt"),
            ca_key_path: dir.join("ca.key"),
            ca_hashed_path: dir.join(format!("{hash}.0")),
            leaf_cert_path: dir.join("leaf.crt"),
            leaf_key_path: dir.join("leaf.key"),
            hash,
        }
    }
}

pub fn init_ca(force: bool) -> Result<CaBundleInfo, String> {
    init_ca_in(&ca_dir(), force)
}

/// Makes whatever is missing, damaged or about to expire.
pub fn init_ca_in(dir: &Path, force: bool) -> Result<CaBundleInfo, String> {
    make_private_dir(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    for folder in dir.parent().into_iter().chain([dir]) {
        let _ = fs::set_permissions(folder, fs::Permissions::from_mode(0o700));
    }

    let existing = read_hash(dir).filter(|_| !force).map(|hash| CaBundleInfo::in_folder(dir, hash));
    if let Some(info) = existing.filter(|info| info.ca_hashed_path.is_file()) {
        if let Some((ca, key)) = load_pair(&info.ca_cert_path, &info.ca_key_path) {
            if leaf_needs_renewal(&info, epoch().as_secs() as i64) {
                let ca = Certificate::read(&ca).ok_or("ca.crt cannot be read")?;
                make_leaf(&info, ca.subject, &key)?;
            }
            return Ok(info);
        }
    }
    make_authority(dir)
}

fn make_authority(dir: &Path) -> Result<CaBundleInfo, String> {
    let now = epoch().as_secs() as i64;
    let (key, pkcs8) = new_key()?;
    // Every installation gets a name of its own, so the certificate cannot be recognized by it.
    let [a, b, c, ..] = key.public_key().as_ref()[1..] else { return Err("the generated key is too short".into()) };
    let subject = name(&format!("Depurate Local Root {a:02x}{b:02x}{c:02x}"), ORGANIZATION);
    let valid = now - DAY..now + 3650 * DAY;
    let extensions = authority_extensions(&key);
    let certificate = Request { subject: &subject, key: &key, valid, extensions }.sign(&subject, &key)?;
    let hash = Certificate::read(&certificate).ok_or("the new certificate cannot be read")?.subject_hash();

    let info = CaBundleInfo::in_folder(dir, hash);
    let pem = to_pem("CERTIFICATE", &certificate);
    save(&info.ca_key_path, to_pem("PRIVATE KEY", &pkcs8).as_bytes(), 0o600)?;
    save(&info.ca_cert_path, pem.as_bytes(), 0o644)?;
    save(&info.ca_hashed_path, pem.as_bytes(), 0o644)?;
    make_leaf(&info, &subject, &key)?;
    // Last, because it marks the others as complete.
    save(&dir.join("ca.hash"), format!("{}\n", info.hash).as_bytes(), 0o644)?;
    Ok(info)
}

fn make_leaf(info: &CaBundleInfo, issuer: &[u8], issuer_key: &EcdsaKeyPair) -> Result<(), String> {
    let now = epoch().as_secs() as i64;
    let (key, pkcs8) = new_key()?;
    let subject = name(HOSTS[0], ORGANIZATION);
    let extensions = server_extensions(HOSTS, &key, issuer_key);
    let request = Request { subject: &subject, key: &key, valid: now - DAY..now + 365 * DAY, extensions };
    let certificate = request.sign(issuer, issuer_key)?;
    save(&info.leaf_key_path, to_pem("PRIVATE KEY", &pkcs8).as_bytes(), 0o600)?;
    save(&info.leaf_cert_path, to_pem("CERTIFICATE", &certificate).as_bytes(), 0o644)
}

/// Whether the leaf is missing, damaged or in its last month.
pub fn leaf_needs_renewal(info: &CaBundleInfo, now: i64) -> bool {
    let leaf = load_pair(&info.leaf_cert_path, &info.leaf_key_path);
    let expires = leaf.and_then(|(leaf, _)| Some(Certificate::read(&leaf)?.expires));
    expires.is_none_or(|expires| expires <= date(now + 30 * DAY))
}

/// Reads a certificate and its key, if they belong together.
fn load_pair(cert: &Path, key: &Path) -> Option<(CertificateDer<'static>, EcdsaKeyPair)> {
    let (cert, key) = (fs::read(cert).ok()?, fs::read(key).ok()?);
    let cert = rustls_pemfile::certs(&mut &cert[..]).next()?.ok()?;
    let key = read_key(rustls_pemfile::private_key(&mut &key[..]).ok()??.secret_der())?;
    contains_bytes(&cert, key.public_key().as_ref()).then_some((cert, key))
}

pub fn read_ca_hash() -> Option<String> {
    read_hash(&ca_dir())
}

fn read_hash(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join("ca.hash")).ok()?;
    let hash = text.trim();
    (hash.len() == 8 && hash.bytes().all(|digit| digit.is_ascii_hexdigit())).then(|| hash.to_owned())
}

/// Whether our certificate stays out of the folders every app shares.
pub fn system_stores_untouched(hash: &str) -> bool {
    let has_ours = |dir: &str| Path::new(dir).join(format!("{hash}.0")).exists();
    hash.is_empty() || ![APEX_CACERTS_DIR, SYSTEM_CACERTS_DIR].into_iter().any(has_ours)
}

pub fn check_ca_permissions() -> (bool, String) {
    let mode = |path: &Path| fs::metadata(path).map(|file| file.permissions().mode() & 0o777).ok();
    let dir = data_dir();
    let shown = dir.display();
    match (mode(&dir), mode(&ca_dir().join("ca.key"))) {
        (Some(d), Some(k)) => (d & 0o077 == 0 && k & 0o177 == 0, format!("{shown} {d:04o}, ca.key {k:04o}")),
        (Some(d), None) => (false, format!("{shown} {d:04o}, ca.key missing")),
        _ => (false, format!("{shown} not initialized")),
    }
}

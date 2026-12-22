//! Writes and reads the few kinds of certificates the daemon needs.

use std::ops::Range;

use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};

use crate::md5::md5_bytes;

const DAY: i64 = 86_400;

const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const OBJECT_ID: u8 = 0x06;
const UTF8_STRING: u8 = 0x0c;
const UTC_TIME: u8 = 0x17;
const GENERALIZED_TIME: u8 = 0x18;
const TRUE: &[u8] = &[0x01, 0x01, 0xff];

const EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const PRIME256V1: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const ECDSA_WITH_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const SERVER_AUTH: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const ORGANIZATION: &[u8] = &[0x55, 0x04, 0x0a];
// The last byte of the extensions' ids, which all start with 2.5.29.
const SUBJECT_KEY_ID: u8 = 14;
const KEY_USAGE: u8 = 15;
const ALTERNATIVE_NAMES: u8 = 17;
const BASIC_CONSTRAINTS: u8 = 19;
const AUTHORITY_KEY_ID: u8 = 35;
const EXTENDED_KEY_USAGE: u8 = 37;

/// Makes a P-256 key. Returns it with its PKCS#8 form for saving.
pub fn new_key() -> Result<(EcdsaKeyPair, Vec<u8>), String> {
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &SystemRandom::new());
    let pkcs8 = pkcs8.map_err(|_| "generating a key failed")?.as_ref().to_vec();
    Ok((read_key(&pkcs8).ok_or("the generated key is unusable")?, pkcs8))
}

pub fn read_key(pkcs8: &[u8]) -> Option<EcdsaKeyPair> {
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8, &SystemRandom::new()).ok()
}

pub struct Request<'a> {
    pub subject: &'a [u8],
    pub key: &'a EcdsaKeyPair,
    /// In seconds since 1970.
    pub valid: Range<i64>,
    pub extensions: Vec<Vec<u8>>,
}

impl Request<'_> {
    pub fn sign(&self, issuer: &[u8], issuer_key: &EcdsaKeyPair) -> Result<Vec<u8>, String> {
        let random = SystemRandom::new();
        let mut serial = [0; 16];
        random.fill(&mut serial).map_err(|_| "no random numbers available")?;
        // It must be positive, and its first byte must not be zero.
        serial[0] = serial[0] & 0x7f | 1;

        let version = [0xa0, 0x03, 0x02, 0x01, 0x02];
        let algorithm = der(SEQUENCE, &[&der(OBJECT_ID, &[ECDSA_WITH_SHA256])]);
        let validity = der(SEQUENCE, &[&der_time(self.valid.start), &der_time(self.valid.end)]);
        let key_kind = der(SEQUENCE, &[&der(OBJECT_ID, &[EC_PUBLIC_KEY]), &der(OBJECT_ID, &[PRIME256V1])]);
        let public_key = der(SEQUENCE, &[&key_kind, &der(BIT_STRING, &[&[0], self.key.public_key().as_ref()])]);
        let extensions = der(0xa3, &[&der(SEQUENCE, &[&self.extensions.concat()])]);
        let serial = der(0x02, &[&serial]);
        let content =
            der(SEQUENCE, &[&version, &serial, &algorithm, issuer, &validity, self.subject, &public_key, &extensions]);
        let signature = issuer_key.sign(&random, &content).map_err(|_| "signing a certificate failed")?;
        Ok(der(SEQUENCE, &[&content, &algorithm, &der(BIT_STRING, &[&[0], signature.as_ref()])]))
    }
}

pub fn name(common_name: &str, organization: &str) -> Vec<u8> {
    let part =
        |id, text: &str| der(SET, &[&der(SEQUENCE, &[&der(OBJECT_ID, &[id]), &der(UTF8_STRING, &[text.as_bytes()])])]);
    der(SEQUENCE, &[&part(ORGANIZATION, organization), &part(COMMON_NAME, common_name)])
}

/// For a certificate that signs others, but whose certificates cannot sign any themselves.
pub fn authority_extensions(key: &EcdsaKeyPair) -> Vec<Vec<u8>> {
    let sign_certificates_and_lists = [1, 0x06];
    vec![
        extension(BASIC_CONSTRAINTS, true, &der(SEQUENCE, &[TRUE, &[0x02, 0x01, 0x00]])),
        extension(KEY_USAGE, true, &der(BIT_STRING, &[&sign_certificates_and_lists])),
        extension(SUBJECT_KEY_ID, false, &der(OCTET_STRING, &[&key_id(key)])),
    ]
}

pub fn server_extensions(hosts: &[&str], key: &EcdsaKeyPair, issuer_key: &EcdsaKeyPair) -> Vec<Vec<u8>> {
    let sign_and_encipher = [5, 0xa0];
    let hosts: Vec<Vec<u8>> = hosts.iter().map(|host| der(0x82, &[host.as_bytes()])).collect();
    vec![
        extension(BASIC_CONSTRAINTS, true, &der(SEQUENCE, &[])),
        extension(KEY_USAGE, true, &der(BIT_STRING, &[&sign_and_encipher])),
        extension(EXTENDED_KEY_USAGE, false, &der(SEQUENCE, &[&der(OBJECT_ID, &[SERVER_AUTH])])),
        extension(ALTERNATIVE_NAMES, false, &der(SEQUENCE, &[&hosts.concat()])),
        extension(SUBJECT_KEY_ID, false, &der(OCTET_STRING, &[&key_id(key)])),
        extension(AUTHORITY_KEY_ID, false, &der(SEQUENCE, &[&der(0x80, &[&key_id(issuer_key)])])),
    ]
}

fn extension(id: u8, is_critical: bool, value: &[u8]) -> Vec<u8> {
    let critical = if is_critical { TRUE } else { &[] };
    der(SEQUENCE, &[&der(OBJECT_ID, &[&[0x55, 0x1d, id]]), critical, &der(OCTET_STRING, &[value])])
}

fn key_id(key: &EcdsaKeyPair) -> Vec<u8> {
    digest(&SHA256, key.public_key().as_ref()).as_ref()[..20].to_vec()
}

/// Encodes one element: its tag, its length and its content.
fn der(tag: u8, content: &[&[u8]]) -> Vec<u8> {
    let content = content.concat();
    let length = content.len().to_be_bytes();
    let length = &length[length.iter().position(|&byte| byte != 0).unwrap_or(length.len() - 1)..];
    let mut out = vec![tag];
    if content.len() >= 0x80 {
        out.push(0x80 | length.len() as u8);
    }
    out.extend_from_slice(length);
    out.extend(content);
    out
}

/// Dates up to 2049 must use the short form, without the century.
fn der_time(unix: i64) -> Vec<u8> {
    let time = date(unix);
    if time.as_str() < "2050" {
        der(UTC_TIME, &[&time.as_bytes()[2..]])
    } else {
        der(GENERALIZED_TIME, &[time.as_bytes()])
    }
}

/// A point in time as `YYYYMMDDhhmmssZ`. Later ones sort after earlier ones.
pub fn date(unix: i64) -> String {
    // Counts years from March, so that a leap day comes last.
    let days = unix.div_euclid(DAY) + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, next_year) = if month < 10 { (month + 3, 0) } else { (month - 9, 1) };
    let year = year + era * 400 + next_year;
    let seconds = unix.rem_euclid(DAY);
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    format!("{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}Z")
}

/// What the daemon reads from a certificate.
#[derive(Debug, PartialEq, Eq)]
pub struct Certificate<'a> {
    pub subject: &'a [u8],
    /// In the form of `date`.
    pub expires: String,
}

impl<'a> Certificate<'a> {
    pub fn read(mut certificate: &'a [u8]) -> Option<Self> {
        let mut content = Element::read(&mut certificate)?.sequence()?;
        let mut content = Element::read(&mut content)?.sequence()?;
        if content.first() == Some(&0xa0) {
            Element::read(&mut content)?; // the version
        }
        let mut next = || Element::read(&mut content);
        let (_serial, _algorithm, _issuer, validity, subject) = (next()?, next()?, next()?, next()?, next()?);
        subject.sequence()?;

        let mut validity = validity.sequence()?;
        let (_start, end) = (Element::read(&mut validity)?, Element::read(&mut validity)?);
        let time = std::str::from_utf8(end.content).ok()?;
        let expires = match end.tag {
            GENERALIZED_TIME => time.to_owned(),
            UTC_TIME if time < "50" => format!("20{time}"),
            UTC_TIME => format!("19{time}"),
            _ => return None,
        };
        Some(Self { subject: subject.whole, expires })
    }

    /// The name Android looks this certificate up by, `openssl x509 -subject_hash_old`.
    pub fn subject_hash(&self) -> String {
        let [a, b, c, d, ..] = md5_bytes(self.subject);
        format!("{:08x}", u32::from_le_bytes([a, b, c, d]))
    }
}

struct Element<'a> {
    tag: u8,
    content: &'a [u8],
    whole: &'a [u8],
}

impl<'a> Element<'a> {
    fn read(from: &mut &'a [u8]) -> Option<Self> {
        let whole = *from;
        let (&[tag, short_length], mut rest) = whole.split_first_chunk()?;
        let mut length = usize::from(short_length);
        if short_length >= 0x80 {
            let bytes = rest.split_off(..length - 0x80).filter(|bytes| matches!(bytes.len(), 1..=4))?;
            length =
                bytes.iter().try_fold(0, |length: usize, &byte| Some(length.checked_mul(256)? + usize::from(byte)))?;
        }
        let content = rest.split_off(..length)?;
        *from = rest;
        Some(Self { tag, content, whole: &whole[..whole.len() - rest.len()] })
    }

    fn sequence(&self) -> Option<&'a [u8]> {
        (self.tag == SEQUENCE).then_some(self.content)
    }
}

pub fn to_pem(label: &str, der: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut pem = format!("-----BEGIN {label}-----\n");
    for line in der.chunks(48) {
        for group in line.chunks(3) {
            let byte = |i| u32::from(group.get(i).copied().unwrap_or(0));
            let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
            let digit = |i: usize| if i <= group.len() { DIGITS[(bits >> (18 - 6 * i) & 63) as usize] } else { b'=' };
            pem.extend([0, 1, 2, 3].map(|i| char::from(digit(i))));
        }
        pem.push('\n');
    }
    pem + &format!("-----END {label}-----\n")
}

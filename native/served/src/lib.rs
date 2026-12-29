//! What a newer build of the app goes through, on a phone (native/vm) as on a desktop (native/host): the site says in a
//! small file which build it has and signs it, the build is fetched, checked, and kept whole or not at all. Only what is
//! made with the key of `vm/ota.pub` is run, whoever holds the site.
use qbix_core::net;
use ring::digest::{SHA256, digest};
use ring::signature::{ED25519, UnparsedPublicKey};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

/// The key a build is signed with (its public half, in hexadecimal).
pub const KEY: &str = include_str!("../../vm/ota.pub");
/// The most a build weighs on the site, and unpacked.
const MOST: u64 = 64 << 20;
const MOST_UNPACKED: u64 = 256 << 20;
/// How many times a build is started without lasting before it is given up.
pub const TRIES: u64 = 3;

fn bytes(hex: &str) -> Option<Vec<u8>> {
    let hex = hex.trim();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()).collect()
}

/// Whether `said` was signed with the key.
pub fn genuine(key: &str, said: &str, signature: &str) -> bool { bytes(key).zip(bytes(signature)).is_some_and(|(key, signature)| UnparsedPublicKey::new(&ED25519, key).verify(said.as_bytes(), &signature).is_ok()) }

/// Whether a file is the one of this digest.
pub fn is(sha256: &str, file: &[u8]) -> bool { bytes(sha256).is_some_and(|d| d == digest(&SHA256, file).as_ref()) }

/// Written whole or not at all.
pub fn keep(to: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = to.with_extension("new");
    let mut file = File::create(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(new, to)
}

/// The numbers kept in a file.
pub fn numbers(file: &Path) -> Vec<u64> { fs::read_to_string(file).unwrap_or_default().split_whitespace().filter_map(|n| n.parse().ok()).collect() }

/// What the site says of a build, in a file of its download/.
pub fn offer<T: serde::de::DeserializeOwned>(server: &str, name: &str) -> Option<T> {
    let ask = net::Request { method: "GET", url: &format!("{}/download/{name}", server.trim_end_matches('/')), token: None, body: None, seconds: 15 };
    net::fetch(&ask).ok().filter(|r| r.status == 200).and_then(|r| serde_json::from_slice(&r.body.ok()?).ok())
}

/// A build from the site's download/, `told` how much of it is here, in hundredths. A network lost is waited for a while.
pub fn fetch(server: &str, name: &str, build: u64, told: impl Fn(u64)) -> Result<Vec<u8>, String> {
    let url = format!("{}/download/{name}?{build}", server.trim_end_matches('/'));
    let mut tried = 0;
    loop {
        tried += 1;
        match net::download(&url, MOST, |here, all| told((here * 100).checked_div(all).unwrap_or(0))) {
            Ok(b) => return Ok(b),
            Err(e) if tried == 5 => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_secs(tried * 3)),
        }
    }
}

/// Unpacks a build (gzip).
pub fn unpack(packed: &[u8], mut to: impl Write) -> io::Result<u64> { io::copy(&mut flate2::read::GzDecoder::new(packed).take(MOST_UNPACKED), &mut to) }

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }

    #[test]
    fn only_what_the_key_signed_is_genuine() {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let key = hex(pair.public_key().as_ref());
        let signature = hex(pair.sign(b"build 9").as_ref());
        assert!(genuine(&key, "build 9", &signature));
        assert!(!genuine(&key, "build 10", &signature), "said of another build");
        assert!(!genuine(KEY, "build 9", &signature), "another key's");
        for wrong in ["", "zz", "é", &signature[2..]] { assert!(!genuine(&key, "build 9", wrong)) }
        assert_eq!(bytes(KEY).map(|k| k.len()), Some(32));
    }

    #[test]
    fn a_file_is_known_by_its_digest() {
        let sum = hex(digest(&SHA256, b"app").as_ref());
        assert!(is(&sum, b"app") && !is(&sum, b"ap") && !is("", b"app"));
    }
}

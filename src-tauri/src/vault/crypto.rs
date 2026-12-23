//! Vault crypto. Only the approved RustCrypto crates (spec: Technical
//! specification): Argon2id for keys from passwords, XChaCha20-Poly1305 for
//! every encrypted value, each with a fresh random 24-byte nonce. Random
//! bytes come from the operating system (OsRng, re-exported by the AEAD
//! crate). Secrets are wiped from memory with `zeroize`.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::rand_core::RngCore;
use chacha20poly1305::aead::{Aead, KeyInit, OsRng, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 24;
pub const SALT_LEN: usize = 16;

pub type Key = Zeroizing<[u8; KEY_LEN]>;

/// Argon2id settings, saved in the vault file so they can be raised later.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct KdfParams {
    /// Memory in KiB.
    pub m: u32,
    /// Passes.
    pub t: u32,
    /// Lanes.
    pub p: u32,
}

/// 64 MiB, 3 passes, 1 lane. Above the OWASP minimum for Argon2id and
/// about half a second on a modern PC. (DECISIONS.md #72)
pub const DEFAULT_KDF: KdfParams = KdfParams { m: 64 * 1024, t: 3, p: 1 };

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CryptoError {
    #[error("Wrong password or key.")]
    BadKey,
    #[error("The vault file looks damaged.")]
    Damaged,
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    OsRng.fill_bytes(&mut b);
    b
}

/// A fresh random key (the vault's data key).
pub fn random_key() -> Key {
    Zeroizing::new(random_bytes::<KEY_LEN>())
}

/// Argon2id: password + salt -> 32-byte key.
pub fn derive_key(secret: &[u8], salt: &[u8], p: KdfParams) -> Result<Key, CryptoError> {
    let params = Params::new(p.m, p.t, p.p, Some(KEY_LEN)).map_err(|_| CryptoError::Damaged)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; KEY_LEN]);
    argon.hash_password_into(secret, salt, out.as_mut()).map_err(|_| CryptoError::Damaged)?;
    Ok(out)
}

/// Encrypts with a fresh nonce. `aad` ties the result to where it is
/// stored (an entry id), so ciphertexts can't be swapped between rows.
/// Returns nonce || ciphertext.
pub fn seal(key: &Key, aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let nonce = random_bytes::<NONCE_LEN>();
    let ct = cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: plaintext, aad }).expect("encrypt never fails for in-memory data");
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

/// Decrypts nonce || ciphertext. Fails on a wrong key or any change.
pub fn open(key: &Key, aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    if sealed.len() < NONCE_LEN + 16 {
        return Err(CryptoError::Damaged);
    }
    let (nonce, ct) = sealed.split_at(NONCE_LEN);
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    cipher.decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad }).map(Zeroizing::new).map_err(|_| CryptoError::BadKey)
}

/// Wraps the data key under a key-encryption key.
pub fn wrap(kek: &Key, label: &[u8], dek: &Key) -> Vec<u8> {
    seal(kek, label, dek.as_ref())
}

pub fn unwrap(kek: &Key, label: &[u8], sealed: &[u8]) -> Result<Key, CryptoError> {
    let raw = open(kek, label, sealed)?;
    if raw.len() != KEY_LEN {
        return Err(CryptoError::Damaged);
    }
    let mut k = Zeroizing::new([0u8; KEY_LEN]);
    k.copy_from_slice(&raw);
    Ok(k)
}

// ---------- Recovery key ----------

/// A one-time recovery key: 25 characters from a 32-letter set, in groups
/// of 5 (125 bits). Printed once at setup.
pub fn recovery_key() -> Zeroizing<String> {
    // 32 symbols. No I, L, O, or U, so it's easy to read off paper.
    const SET: &[u8] = b"ABCDEFGHJKMNPQRSTVWXYZ0123456789";
    let bytes = Zeroizing::new(random_bytes::<25>());
    let mut s = Zeroizing::new(String::with_capacity(29));
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && i % 5 == 0 {
            s.push('-');
        }
        // 256 is a multiple of 32, so b % 32 has no bias.
        s.push(SET[(*b % 32) as usize] as char);
    }
    s
}

/// Normalizes a typed recovery key: upper case, no spaces or dashes.
pub fn normalize_recovery(input: &str) -> Zeroizing<String> {
    Zeroizing::new(input.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect())
}

// ---------- Password generator ----------

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct GenOptions {
    pub length: usize,
    pub upper: bool,
    pub lower: bool,
    pub digits: bool,
    pub symbols: bool,
}

/// An unbiased random index below `n` (rejection sampling).
fn below(n: u32) -> u32 {
    let zone = u32::MAX - (u32::MAX % n);
    loop {
        let v = OsRng.next_u32();
        if v < zone {
            return v % n;
        }
    }
}

/// A random password with at least one character from each chosen set.
pub fn generate(o: GenOptions) -> Result<Zeroizing<String>, String> {
    let sets: Vec<&[u8]> = [
        (o.upper, b"ABCDEFGHJKLMNPQRSTUVWXYZ" as &[u8]),
        (o.lower, b"abcdefghijkmnopqrstuvwxyz"),
        (o.digits, b"23456789"),
        (o.symbols, b"!@#$%^&*-_=+?"),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, s)| s)
    .collect();
    if sets.is_empty() {
        return Err("Pick at least one kind of character.".into());
    }
    if !(8..=128).contains(&o.length) || o.length < sets.len() {
        return Err("Length must be 8 to 128.".into());
    }
    let all: Vec<u8> = sets.concat();
    let mut chars: Zeroizing<Vec<u8>> = Zeroizing::new(sets.iter().map(|s| s[below(s.len() as u32) as usize]).collect());
    while chars.len() < o.length {
        chars.push(all[below(all.len() as u32) as usize]);
    }
    // Shuffle so the required characters aren't always first.
    for i in (1..chars.len()).rev() {
        let j = below(i as u32 + 1) as usize;
        chars.swap(i, j);
    }
    Ok(Zeroizing::new(String::from_utf8(chars.to_vec()).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: KdfParams = KdfParams { m: 256, t: 1, p: 1 };

    #[test]
    fn seal_and_open() {
        let k = random_key();
        let s = seal(&k, b"id1", b"hunter2");
        assert_eq!(open(&k, b"id1", &s).unwrap().as_slice(), b"hunter2");
        // Wrong row, wrong key, or a flipped bit all fail.
        assert_eq!(open(&k, b"id2", &s), Err(CryptoError::BadKey));
        assert_eq!(open(&random_key(), b"id1", &s), Err(CryptoError::BadKey));
        let mut bad = s.clone();
        bad[30] ^= 1;
        assert!(open(&k, b"id1", &bad).is_err());
        // Fresh nonce every time.
        assert_ne!(seal(&k, b"id1", b"x")[..NONCE_LEN], seal(&k, b"id1", b"x")[..NONCE_LEN]);
    }

    #[test]
    fn derive_is_stable_and_salted() {
        let a = derive_key(b"pw", b"saltsaltsaltsalt", FAST).unwrap();
        let b = derive_key(b"pw", b"saltsaltsaltsalt", FAST).unwrap();
        let c = derive_key(b"pw", b"othersaltothersa", FAST).unwrap();
        assert_eq!(*a, *b);
        assert_ne!(*a, *c);
    }

    #[test]
    fn wrap_unwrap() {
        let kek = random_key();
        let dek = random_key();
        let w = wrap(&kek, b"dek-pw", &dek);
        assert_eq!(*unwrap(&kek, b"dek-pw", &w).unwrap(), *dek);
        assert!(unwrap(&kek, b"dek-rk", &w).is_err());
    }

    #[test]
    fn recovery_key_shape() {
        let k = recovery_key();
        assert_eq!(k.len(), 29);
        assert_eq!(k.matches('-').count(), 4);
        assert_eq!(normalize_recovery(&k.to_lowercase()).len(), 25);
    }

    #[test]
    fn generator() {
        let p = generate(GenOptions { length: 20, upper: true, lower: true, digits: true, symbols: true }).unwrap();
        assert_eq!(p.len(), 20);
        assert!(p.chars().any(|c| c.is_ascii_uppercase()));
        assert!(p.chars().any(|c| c.is_ascii_digit()));
        assert!(generate(GenOptions { length: 4, upper: true, lower: false, digits: false, symbols: false }).is_err());
        assert!(generate(GenOptions { length: 12, upper: false, lower: false, digits: false, symbols: false }).is_err());
    }
}

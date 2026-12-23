//! Password vault (`vault.db`), Phase 3.
//!
//! Binding design (docs/SPEC.md, Email and accounts): a separate file with
//! its own master password. Argon2id turns the master password into a key
//! that unlocks a random data key. Each entry is encrypted on its own with
//! XChaCha20-Poly1305 and a fresh nonce. A one-time recovery key also
//! unlocks the data key. Secrets are wiped from memory with `zeroize`.
//!
//! Walled off: vault data never goes into search, logs, the timeline,
//! plain backups, or any AI call. Errors never include secrets.

pub mod crypto;
pub mod health;
pub mod import;
pub mod inventory;

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crypto::{CryptoError, Key, KdfParams};

/// Spec: the vault locks after 5 minutes idle.
pub const IDLE_LOCK: Duration = Duration::from_secs(5 * 60);
/// Master password minimum. (DECISIONS.md #72)
pub const MIN_MASTER: usize = 12;

const SCHEMA: &str = include_str!("../../../migrations/vault_0001_init.sql");
const LABEL_PW: &[u8] = b"mylife-vault dek/password v1";
const LABEL_RK: &[u8] = b"mylife-vault dek/recovery v1";

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("No vault yet. Set one up first.")]
    NotCreated,
    #[error("A vault already exists.")]
    Exists,
    #[error("The vault is locked.")]
    Locked,
    #[error("Wrong master password.")]
    WrongPassword,
    #[error("That recovery key doesn't match.")]
    WrongRecovery,
    #[error("Master password must be at least {0} characters.")]
    TooShort(usize),
    #[error("{0}")]
    Invalid(String),
    #[error("The vault file looks damaged.")]
    Damaged,
    #[error("Vault file error.")]
    Db(#[from] rusqlite::Error),
}

impl From<CryptoError> for VaultError {
    fn from(e: CryptoError) -> Self {
        match e {
            CryptoError::BadKey => VaultError::WrongPassword,
            CryptoError::Damaged => VaultError::Damaged,
        }
    }
}

/// What one entry holds. Only ever in memory while the vault is open.
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Secret {
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub notes: String,
}

impl Drop for Secret {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.username.zeroize();
        self.password.zeroize();
        self.notes.zeroize();
    }
}

impl std::fmt::Debug for Secret {
    // Never print secrets, even by accident.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EntryMeta {
    pub id: String,
    pub account_item_id: String,
    pub changed_at: String,
}

/// An open vault. Dropping it closes the file and wipes the key.
pub struct Session {
    conn: Connection,
    dek: Key,
    pub last_used: Instant,
    pub opened_at: Instant,
}

fn open_file(path: &Path) -> Result<Connection, VaultError> {
    let c = Connection::open(path)?;
    c.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA secure_delete = ON;")?;
    Ok(c)
}

fn meta(c: &Connection, key: &str) -> Result<Vec<u8>, VaultError> {
    c.query_row("SELECT value FROM vault_meta WHERE key = ?1", params![key], |r| r.get(0)).optional()?.ok_or(VaultError::Damaged)
}

fn set_meta(c: &Connection, key: &str, value: &[u8]) -> Result<(), VaultError> {
    c.execute("INSERT INTO vault_meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])?;
    Ok(())
}

fn kdf(c: &Connection) -> Result<KdfParams, VaultError> {
    serde_json::from_slice(&meta(c, "kdf")?).map_err(|_| VaultError::Damaged)
}

pub fn exists(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    Connection::open(path)
        .and_then(|c| c.query_row("SELECT count(*) FROM vault_meta WHERE key = 'dek_pw'", [], |r| r.get::<_, i64>(0)))
        .map(|n| n > 0)
        .unwrap_or(false)
}

fn check_master(master: &str) -> Result<(), VaultError> {
    if master.chars().count() < MIN_MASTER {
        return Err(VaultError::TooShort(MIN_MASTER));
    }
    Ok(())
}

/// Sets up a new vault. Returns the open session and the recovery key,
/// which is shown once and never stored in plain form.
pub fn create(path: &Path, master: &str, params: KdfParams) -> Result<(Session, Zeroizing<String>), VaultError> {
    if exists(path) {
        return Err(VaultError::Exists);
    }
    check_master(master)?;
    let c = open_file(path)?;
    c.execute_batch(SCHEMA)?;
    let dek = crypto::random_key();
    let salt_pw = crypto::random_bytes::<{ crypto::SALT_LEN }>();
    let salt_rk = crypto::random_bytes::<{ crypto::SALT_LEN }>();
    let kek_pw = crypto::derive_key(master.as_bytes(), &salt_pw, params)?;
    let rk = crypto::recovery_key();
    let kek_rk = crypto::derive_key(crypto::normalize_recovery(&rk).as_bytes(), &salt_rk, params)?;
    set_meta(&c, "version", b"1")?;
    set_meta(&c, "kdf", &serde_json::to_vec(&params).unwrap_or_default())?;
    set_meta(&c, "salt_pw", &salt_pw)?;
    set_meta(&c, "salt_rk", &salt_rk)?;
    set_meta(&c, "dek_pw", &crypto::wrap(&kek_pw, LABEL_PW, &dek))?;
    set_meta(&c, "dek_rk", &crypto::wrap(&kek_rk, LABEL_RK, &dek))?;
    c.pragma_update(None, "user_version", 1)?;
    let now = Instant::now();
    Ok((Session { conn: c, dek, last_used: now, opened_at: now }, rk))
}

pub fn unlock(path: &Path, master: &str) -> Result<Session, VaultError> {
    if !exists(path) {
        return Err(VaultError::NotCreated);
    }
    let c = open_file(path)?;
    let kek = crypto::derive_key(master.as_bytes(), &meta(&c, "salt_pw")?, kdf(&c)?)?;
    let dek = crypto::unwrap(&kek, LABEL_PW, &meta(&c, "dek_pw")?)?;
    let now = Instant::now();
    Ok(Session { conn: c, dek, last_used: now, opened_at: now })
}

/// Lost master password: the recovery key opens the vault and sets a new one.
pub fn recover(path: &Path, recovery: &str, new_master: &str) -> Result<Session, VaultError> {
    if !exists(path) {
        return Err(VaultError::NotCreated);
    }
    check_master(new_master)?;
    let c = open_file(path)?;
    let params = kdf(&c)?;
    let kek_rk = crypto::derive_key(crypto::normalize_recovery(recovery).as_bytes(), &meta(&c, "salt_rk")?, params)?;
    let dek = crypto::unwrap(&kek_rk, LABEL_RK, &meta(&c, "dek_rk")?).map_err(|_| VaultError::WrongRecovery)?;
    let now = Instant::now();
    let mut s = Session { conn: c, dek, last_used: now, opened_at: now };
    s.set_master(new_master)?;
    Ok(s)
}

impl Session {
    pub fn touch(&mut self) {
        self.last_used = Instant::now();
    }

    pub fn idle_too_long(&self) -> bool {
        self.last_used.elapsed() >= IDLE_LOCK
    }

    /// New master password. Entries stay as they are; only the data key is re-wrapped.
    pub fn set_master(&mut self, new_master: &str) -> Result<(), VaultError> {
        check_master(new_master)?;
        let salt = crypto::random_bytes::<{ crypto::SALT_LEN }>();
        let kek = crypto::derive_key(new_master.as_bytes(), &salt, kdf(&self.conn)?)?;
        let tx = self.conn.unchecked_transaction()?;
        set_meta(&tx, "salt_pw", &salt)?;
        set_meta(&tx, "dek_pw", &crypto::wrap(&kek, LABEL_PW, &self.dek))?;
        tx.commit()?;
        Ok(())
    }

    /// Checks the master password again (before showing a password after a while).
    pub fn verify_master(&self, master: &str) -> Result<(), VaultError> {
        let kek = crypto::derive_key(master.as_bytes(), &meta(&self.conn, "salt_pw")?, kdf(&self.conn)?)?;
        crypto::unwrap(&kek, LABEL_PW, &meta(&self.conn, "dek_pw")?)?;
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<EntryMeta>, VaultError> {
        let mut stmt = self.conn.prepare("SELECT id, account_item_id, changed_at FROM vault_entries ORDER BY changed_at DESC")?;
        let out = stmt
            .query_map([], |r| Ok(EntryMeta { id: r.get(0)?, account_item_id: r.get(1)?, changed_at: r.get(2)? }))?
            .collect::<Result<_, _>>()?;
        Ok(out)
    }

    fn decrypt(&self, id: &str, nonce: &[u8], ct: &[u8]) -> Result<Secret, VaultError> {
        let mut sealed = Zeroizing::new(Vec::with_capacity(nonce.len() + ct.len()));
        sealed.extend_from_slice(nonce);
        sealed.extend_from_slice(ct);
        let raw = crypto::open(&self.dek, id.as_bytes(), &sealed).map_err(|_| VaultError::Damaged)?;
        serde_json::from_slice(&raw).map_err(|_| VaultError::Damaged)
    }

    /// The secret for an account, if one is saved.
    pub fn get(&self, account_item_id: &str) -> Result<Option<Secret>, VaultError> {
        let row: Option<(String, Vec<u8>, Vec<u8>)> = self
            .conn
            .query_row("SELECT id, nonce, ciphertext FROM vault_entries WHERE account_item_id = ?1", params![account_item_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        row.map(|(id, n, c)| self.decrypt(&id, &n, &c)).transpose()
    }

    /// Every secret, for the health check. Kept in memory only.
    pub fn all(&self) -> Result<Vec<(String, Secret)>, VaultError> {
        let mut stmt = self.conn.prepare("SELECT id, account_item_id, nonce, ciphertext FROM vault_entries")?;
        let rows: Vec<(String, String, Vec<u8>, Vec<u8>)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
        rows.into_iter().map(|(id, acct, n, c)| Ok((acct, self.decrypt(&id, &n, &c)?))).collect()
    }

    /// Saves (or replaces) the secret for an account. Returns true if the
    /// password itself changed.
    pub fn put(&self, account_item_id: &str, s: &Secret, now_iso: &str) -> Result<bool, VaultError> {
        if s.password.chars().count() > 1000 || s.username.chars().count() > 500 || s.notes.chars().count() > 10_000 {
            return Err(VaultError::Invalid("That's too long.".into()));
        }
        let old = self.get(account_item_id)?;
        let changed = old.as_ref().is_none_or(|o| o.password != s.password);
        let id: String = self
            .conn
            .query_row("SELECT id FROM vault_entries WHERE account_item_id = ?1", params![account_item_id], |r| r.get(0))
            .optional()?
            .unwrap_or_else(crate::db::ids::new_id);
        let plain = Zeroizing::new(serde_json::to_vec(s).map_err(|_| VaultError::Damaged)?);
        let sealed = crypto::seal(&self.dek, id.as_bytes(), &plain);
        let (nonce, ct) = sealed.split_at(crypto::NONCE_LEN);
        self.conn.execute(
            "INSERT INTO vault_entries (id, account_item_id, nonce, ciphertext, changed_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET nonce = excluded.nonce, ciphertext = excluded.ciphertext, changed_at = excluded.changed_at",
            params![id, account_item_id, nonce, ct, now_iso],
        )?;
        Ok(changed)
    }

    /// Removes an account's secret. Called only after you confirm.
    pub fn delete(&self, account_item_id: &str) -> Result<(), VaultError> {
        self.conn.execute("DELETE FROM vault_entries WHERE account_item_id = ?1", params![account_item_id])?;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const FAST: KdfParams = KdfParams { m: 256, t: 1, p: 1 };

    fn s(u: &str, p: &str) -> Secret {
        Secret { username: u.into(), password: p.into(), notes: String::new() }
    }

    #[test]
    fn create_unlock_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.db");
        assert!(matches!(create(&path, "short", FAST), Err(VaultError::TooShort(_))));
        let (v, rk) = create(&path, "correct horse battery", FAST).unwrap();
        assert!(exists(&path));
        assert!(v.put("acct1", &s("me@x.com", "p@ss-one"), "2027-01-01T00:00:00Z").unwrap());
        assert!(!v.put("acct1", &s("me@x.com", "p@ss-one"), "2027-01-02T00:00:00Z").unwrap());
        drop(v);
        assert!(matches!(unlock(&path, "wrong password!!"), Err(VaultError::WrongPassword)));
        let v = unlock(&path, "correct horse battery").unwrap();
        assert_eq!(v.get("acct1").unwrap().unwrap().password, "p@ss-one");
        assert_eq!(v.list().unwrap().len(), 1);
        // The file never holds the password in plain text.
        drop(v);
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(8).any(|w| w == b"p@ss-one"));
        // Recovery key sets a new master password.
        assert!(matches!(recover(&path, "AAAAA-BBBBB-CCCCC-DDDDD-EEEEE", "new master pass"), Err(VaultError::WrongRecovery)));
        let v = recover(&path, &rk.to_lowercase().replace('-', " "), "new master pass").unwrap();
        assert_eq!(v.get("acct1").unwrap().unwrap().username, "me@x.com");
        drop(v);
        assert!(unlock(&path, "correct horse battery").is_err());
        let mut v = unlock(&path, "new master pass").unwrap();
        v.set_master("third master pass").unwrap();
        assert!(v.verify_master("third master pass").is_ok());
        assert!(v.verify_master("new master pass").is_err());
        v.delete("acct1").unwrap();
        assert!(v.get("acct1").unwrap().is_none());
        assert!(matches!(create(&path, "correct horse battery", FAST), Err(VaultError::Exists)));
    }

    #[test]
    fn swapped_rows_fail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.db");
        let (v, _) = create(&path, "correct horse battery", FAST).unwrap();
        v.put("a", &s("a", "aaa"), "t").unwrap();
        v.put("b", &s("b", "bbb"), "t").unwrap();
        // Move a's ciphertext onto b's row: it must not decrypt.
        v.conn.execute("UPDATE vault_entries SET nonce = (SELECT nonce FROM vault_entries WHERE account_item_id = 'a'), ciphertext = (SELECT ciphertext FROM vault_entries WHERE account_item_id = 'a') WHERE account_item_id = 'b'", []).unwrap();
        assert!(v.get("b").is_err());
    }
}

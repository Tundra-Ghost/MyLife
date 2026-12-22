//! API keys and tokens in Windows Credential Manager (spec: `keyring` crate).
//!
//! Each secret is stored under the service name "MyLife" and a short key,
//! for example "google.refresh_token". Nothing here is ever written to the
//! database, a log, or a file.

const SERVICE: &str = "MyLife";

fn entry(key: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, key).map_err(|_| "Windows Credential Manager is not available.".to_string())
}

/// Reads a secret. `None` if it was never saved.
pub fn get(key: &str) -> Result<Option<String>, String> {
    match entry(key)?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err("Could not read from Windows Credential Manager.".into()),
    }
}

pub fn set(key: &str, value: &str) -> Result<(), String> {
    entry(key)?.set_password(value).map_err(|_| "Could not save to Windows Credential Manager.".to_string())
}

/// Removes a secret. Fine if it is already gone.
pub fn delete(key: &str) -> Result<(), String> {
    match entry(key)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err("Could not remove from Windows Credential Manager.".into()),
    }
}

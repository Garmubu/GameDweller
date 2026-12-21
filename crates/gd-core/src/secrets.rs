//! Secret storage.
//!
//! Secrets (API keys, passwords) are never written to files, logs or the database. The
//! database only holds the *name* of an entry; the value lives in the Windows Credential
//! Manager through [`KeyringStore`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::error::{CoreError, CoreResult};

/// Service name under which every GameDweller credential is stored.
pub const KEYRING_SERVICE: &str = "GameDweller";

/// Abstraction over the secret storage, so business logic can be tested without the
/// operating system vault.
pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> CoreResult<Option<String>>;
    fn set(&self, name: &str, value: &str) -> CoreResult<()>;
    fn delete(&self, name: &str) -> CoreResult<()>;
}

/// Shared handle to a secret store.
pub type SharedSecretStore = Arc<dyn SecretStore>;

/// Windows Credential Manager store.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringStore;

impl KeyringStore {
    fn entry(name: &str) -> CoreResult<keyring::Entry> {
        keyring::Entry::new(KEYRING_SERVICE, name).map_err(|e| CoreError::Secret(e.to_string()))
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, name: &str) -> CoreResult<Option<String>> {
        match Self::entry(name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(CoreError::Secret(error.to_string())),
        }
    }

    fn set(&self, name: &str, value: &str) -> CoreResult<()> {
        Self::entry(name)?
            .set_password(value)
            .map_err(|e| CoreError::Secret(e.to_string()))
    }

    fn delete(&self, name: &str) -> CoreResult<()> {
        match Self::entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(CoreError::Secret(error.to_string())),
        }
    }
}

/// In-memory store, for tests.
#[derive(Debug, Default)]
pub struct MemoryStore {
    values: Mutex<HashMap<String, String>>,
}

impl MemoryStore {
    fn lock(&self) -> CoreResult<std::sync::MutexGuard<'_, HashMap<String, String>>> {
        self.values
            .lock()
            .map_err(|_| CoreError::Secret("memory store poisoned".into()))
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, name: &str) -> CoreResult<Option<String>> {
        Ok(self.lock()?.get(name).cloned())
    }

    fn set(&self, name: &str, value: &str) -> CoreResult<()> {
        self.lock()?.insert(name.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, name: &str) -> CoreResult<()> {
        self.lock()?.remove(name);
        Ok(())
    }
}

/// Well-known secret names.
pub mod names {
    pub const IGDB_CLIENT_ID: &str = "igdb.client_id";
    pub const IGDB_CLIENT_SECRET: &str = "igdb.client_secret";
    /// Prowlarr API key of version 0.1 (synchronisation removed in 0.2): deleted at startup.
    pub const PROWLARR_API_KEY: &str = "prowlarr.api_key";

    /// Entry holding the API key of a manually added indexer.
    pub fn indexer_api_key(indexer_id: i64) -> String {
        format!("indexer.{indexer_id}.api_key")
    }

    /// Entry holding a secret setting (password, cookie, API key...) of a catalog site.
    pub fn indexer_setting(indexer_id: i64, field: &str) -> String {
        format!("indexer.{indexer_id}.setting.{field}")
    }

    /// Entry holding the credentials of a download client (for the integrated client, those
    /// of its proxy).
    pub fn download_client_credentials(client_id: i64) -> String {
        format!("download_client.{client_id}.credentials")
    }

    /// Password of the protected archives of a download (deleted with the download).
    pub fn download_archive_password(download_id: i64) -> String {
        format!("download.{download_id}.archive_password")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trip() {
        let store = MemoryStore::default();
        assert_eq!(store.get("a").unwrap(), None);
        store.set("a", "secret").unwrap();
        assert_eq!(store.get("a").unwrap().as_deref(), Some("secret"));
        store.delete("a").unwrap();
        assert_eq!(store.get("a").unwrap(), None);
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(names::indexer_api_key(3), "indexer.3.api_key");
        assert_eq!(
            names::indexer_setting(3, "cookie"),
            "indexer.3.setting.cookie"
        );
        assert_eq!(
            names::download_client_credentials(1),
            "download_client.1.credentials"
        );
    }
}

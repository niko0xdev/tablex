//! macOS Keychain-backed secret store with ephemeral memory overlay.
//!
//! Security policy:
//! - Persistent secrets are stored ONLY in macOS Keychain via `Security.framework`.
//! - No plaintext disk fallback is ever performed when Keychain access fails.
//! - Ephemeral secrets (when "Remember password" is unchecked) live only in zeroizing memory.

use ds_domain::{
    AppError, AppResult, ConnectionProfile, ErrorCategory, SecretStore, SecretString, TransportHop,
};
use std::collections::HashMap;
use std::sync::RwLock;

pub const KEYCHAIN_SERVICE: &str = "dev.tablex.app";

/// Ephemeral in-memory secret store (zeroized on drop). Used for session-only credentials and tests.
#[derive(Default)]
pub struct MemorySecretStore {
    entries: RwLock<HashMap<String, SecretString>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemorySecretStore {
    fn put_persistent(&self, handle: &str, secret: &SecretString) -> AppResult<()> {
        self.put_ephemeral(handle, secret)
    }

    fn get(&self, handle: &str) -> AppResult<Option<SecretString>> {
        let guard = self
            .entries
            .read()
            .map_err(|_| AppError::local_storage("Secret store lock poisoned"))?;
        Ok(guard.get(handle).cloned())
    }

    fn delete(&self, handle: &str) -> AppResult<()> {
        let mut guard = self
            .entries
            .write()
            .map_err(|_| AppError::local_storage("Secret store lock poisoned"))?;
        guard.remove(handle);
        Ok(())
    }

    fn put_ephemeral(&self, handle: &str, secret: &SecretString) -> AppResult<()> {
        let mut guard = self
            .entries
            .write()
            .map_err(|_| AppError::local_storage("Secret store lock poisoned"))?;
        guard.insert(handle.to_string(), secret.clone());
        Ok(())
    }
}

/// Keychain services the app stored secrets under before, newest first. A secret missing from
/// `KEYCHAIN_SERVICE` is looked up here, copied to the current service, and removed from the old
/// one, so saved passwords survive a rename without a bulk move of every item.
pub const LEGACY_KEYCHAIN_SERVICES: &[&str] = &["dev.databasestudio.app"];

/// Why a Keychain call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeychainFailure {
    /// `Security.framework` returned this `OSStatus`.
    Status(i32),
    /// A create-only operation found an existing item.
    AlreadyExists,
    /// Persistent Keychain storage is not available on this platform.
    Unsupported,
}

impl KeychainFailure {
    fn detail(self) -> String {
        match self {
            Self::Status(code) => format!("Keychain error code: {code}"),
            Self::AlreadyExists => "A Keychain item already exists".into(),
            Self::Unsupported => "Keychain storage is not available on this platform".into(),
        }
    }
}

/// Generic-password access keyed by Keychain service and account. `SystemKeychain` is the real
/// one; tests use an in-memory stand-in.
pub trait KeychainBackend: Send + Sync {
    fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), KeychainFailure>;
    /// Creates a new item, returning `AlreadyExists` without changing an existing item.
    fn create(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), KeychainFailure>;
    /// `Ok(None)` when no item exists.
    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, KeychainFailure>;
    /// `Ok(())` when no item exists.
    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainFailure>;
}

/// The macOS login Keychain through `Security.framework`.
pub struct SystemKeychain;

#[cfg(target_os = "macos")]
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

impl KeychainBackend for SystemKeychain {
    fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), KeychainFailure> {
        #[cfg(target_os = "macos")]
        {
            security_framework::passwords::set_generic_password(service, account, secret)
                .map_err(|e| KeychainFailure::Status(e.code()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (service, account, secret);
            Err(KeychainFailure::Unsupported)
        }
    }

    fn create(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), KeychainFailure> {
        #[cfg(target_os = "macos")]
        {
            use security_framework::os::macos::keychain::SecKeychain;
            const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
            SecKeychain::default()
                .and_then(|keychain| keychain.add_generic_password(service, account, secret))
                .map_err(|error| match error.code() {
                    ERR_SEC_DUPLICATE_ITEM => KeychainFailure::AlreadyExists,
                    code => KeychainFailure::Status(code),
                })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (service, account, secret);
            Err(KeychainFailure::Unsupported)
        }
    }

    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, KeychainFailure> {
        #[cfg(target_os = "macos")]
        {
            match security_framework::passwords::get_generic_password(service, account) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
                Err(e) => Err(KeychainFailure::Status(e.code())),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (service, account);
            Ok(None)
        }
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainFailure> {
        #[cfg(target_os = "macos")]
        {
            match security_framework::passwords::delete_generic_password(service, account) {
                Ok(()) => Ok(()),
                Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
                Err(e) => Err(KeychainFailure::Status(e.code())),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (service, account);
            Ok(())
        }
    }
}

/// Production macOS Keychain store with an ephemeral in-memory layer for unremembered passwords.
pub struct KeychainSecretStore {
    service: String,
    legacy_services: Vec<String>,
    backend: Box<dyn KeychainBackend>,
    ephemeral: MemorySecretStore,
}

impl KeychainSecretStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            legacy_services: Vec::new(),
            backend: Box::new(SystemKeychain),
            ephemeral: MemorySecretStore::new(),
        }
    }

    /// Services to read a missing secret from, and to clear when a secret is deleted.
    pub fn with_legacy_services(mut self, services: &[&str]) -> Self {
        self.legacy_services = services.iter().map(|s| s.to_string()).collect();
        self
    }

    /// Replaces the Keychain access, for tests.
    pub fn with_backend(mut self, backend: impl KeychainBackend + 'static) -> Self {
        self.backend = Box::new(backend);
        self
    }

    fn read_error(failure: KeychainFailure) -> AppError {
        AppError::new(
            ErrorCategory::PermissionDenied,
            "Unable to read credential from macOS Keychain",
        )
        .with_detail(failure.detail())
        .with_remediation("Unlock your macOS login Keychain or grant TableX access when prompted.")
    }

    fn decode(bytes: Vec<u8>) -> AppResult<SecretString> {
        String::from_utf8(bytes)
            .map(SecretString::new)
            .map_err(|_| AppError::local_storage("Keychain secret was not valid UTF-8"))
    }

    /// Finds `handle` under a legacy service. When found, the secret is copied to the current
    /// service and the legacy item is removed; if the copy fails the legacy item is kept, so
    /// the secret is never lost, and the next read tries again.
    fn take_from_legacy(&self, handle: &str) -> AppResult<Option<SecretString>> {
        for legacy in &self.legacy_services {
            let Some(bytes) = self.backend.get(legacy, handle).map_err(Self::read_error)? else {
                continue;
            };
            let secret = Self::decode(bytes)?;
            match self
                .backend
                .create(&self.service, handle, secret.expose().as_bytes())
            {
                Ok(()) => {
                    let _ = self.backend.delete(legacy, handle);
                }
                Err(KeychainFailure::AlreadyExists) => {
                    return self
                        .backend
                        .get(&self.service, handle)
                        .map_err(Self::read_error)?
                        .map(Self::decode)
                        .transpose();
                }
                Err(_) => {}
            }
            return Ok(Some(secret));
        }
        Ok(None)
    }
}

impl Default for KeychainSecretStore {
    fn default() -> Self {
        Self::new(KEYCHAIN_SERVICE).with_legacy_services(LEGACY_KEYCHAIN_SERVICES)
    }
}

impl SecretStore for KeychainSecretStore {
    fn put_persistent(&self, handle: &str, secret: &SecretString) -> AppResult<()> {
        self.backend
            .set(&self.service, handle, secret.expose().as_bytes())
            .map_err(|failure| match failure {
                KeychainFailure::Unsupported => AppError::unsupported(
                    "Persistent Keychain storage is only implemented for macOS",
                ),
                KeychainFailure::Status(_) | KeychainFailure::AlreadyExists => AppError::new(
                    ErrorCategory::PermissionDenied,
                    "Unable to store credential in macOS Keychain",
                )
                .with_detail(failure.detail())
                .with_remediation(
                    "Check macOS Keychain Access permissions for TableX, or uncheck 'Remember password' to use session-only memory.",
                ),
            })?;
        // Also keep fresh copy in ephemeral cache for the active session
        self.ephemeral.put_ephemeral(handle, secret)?;
        Ok(())
    }

    fn get(&self, handle: &str) -> AppResult<Option<SecretString>> {
        if let Some(ephemeral) = self.ephemeral.get(handle)? {
            return Ok(Some(ephemeral));
        }
        match self
            .backend
            .get(&self.service, handle)
            .map_err(Self::read_error)?
        {
            Some(bytes) => Self::decode(bytes).map(Some),
            None => self.take_from_legacy(handle),
        }
    }

    fn delete(&self, handle: &str) -> AppResult<()> {
        self.ephemeral.delete(handle)?;
        for service in self
            .legacy_services
            .iter()
            .chain(std::iter::once(&self.service))
        {
            self.backend.delete(service, handle).map_err(|failure| {
                AppError::new(
                    ErrorCategory::PermissionDenied,
                    "Unable to delete credential from macOS Keychain",
                )
                .with_detail(failure.detail())
            })?;
        }
        Ok(())
    }

    fn put_ephemeral(&self, handle: &str, secret: &SecretString) -> AppResult<()> {
        self.ephemeral.put_ephemeral(handle, secret)
    }
}

/// Every secret handle a connection profile can own: the database credential (its saved
/// reference, or the default handle derived from the profile ID) and any SSH or SOCKS5 secrets
/// along its route. Duplicates are removed; order is stable.
pub fn profile_secret_handles(profile: &ConnectionProfile) -> Vec<String> {
    let mut handles = vec![profile.secret_handle()];
    let default_handle = format!("profile:{}:db_auth", profile.id);
    if !handles.contains(&default_handle) {
        handles.push(default_handle);
    }
    for hop in &profile.transport.hops {
        let refs: Vec<&Option<String>> = match hop {
            TransportHop::Ssh {
                passphrase_secret_ref,
                password_secret_ref,
                ..
            } => vec![passphrase_secret_ref, password_secret_ref],
            TransportHop::Socks5 {
                password_secret_ref,
                ..
            } => vec![password_secret_ref],
            _ => Vec::new(),
        };
        for handle in refs.into_iter().flatten() {
            if !handles.contains(handle) {
                handles.push(handle.clone());
            }
        }
    }
    handles
}

/// Removes every secret a connection profile owns, from the Keychain and the session memory.
/// Missing items are not an error. Stops at the first failure so the caller can keep the
/// profile (and retry) instead of leaving an orphaned Keychain item behind.
pub fn delete_profile_secrets(
    store: &dyn SecretStore,
    profile: &ConnectionProfile,
) -> AppResult<()> {
    for handle in profile_secret_handles(profile) {
        store.delete(&handle)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ds_domain::{EngineKind, Environment};
    use std::sync::{Arc, Mutex};

    type FakeItems = HashMap<(String, String), Vec<u8>>;

    /// In-memory Keychain keyed by (service, account), with an optional service whose writes fail.
    #[derive(Clone, Default)]
    struct FakeKeychain {
        items: Arc<Mutex<FakeItems>>,
        failing_service: Option<String>,
        saved_during_migration: Option<Vec<u8>>,
    }

    impl FakeKeychain {
        fn insert(&self, service: &str, account: &str, secret: &str) {
            self.items.lock().unwrap().insert(
                (service.to_string(), account.to_string()),
                secret.as_bytes().to_vec(),
            );
        }

        fn has(&self, service: &str, account: &str) -> bool {
            self.items
                .lock()
                .unwrap()
                .contains_key(&(service.to_string(), account.to_string()))
        }
    }

    impl KeychainBackend for FakeKeychain {
        fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), KeychainFailure> {
            if self.failing_service.as_deref() == Some(service) {
                return Err(KeychainFailure::Status(-25293));
            }
            self.items
                .lock()
                .unwrap()
                .insert((service.to_string(), account.to_string()), secret.to_vec());
            Ok(())
        }

        fn create(
            &self,
            service: &str,
            account: &str,
            secret: &[u8],
        ) -> Result<(), KeychainFailure> {
            if self.failing_service.as_deref() == Some(service) {
                return Err(KeychainFailure::Status(-25293));
            }
            let mut items = self.items.lock().unwrap();
            let key = (service.to_string(), account.to_string());
            if let Some(value) = &self.saved_during_migration {
                items.insert(key.clone(), value.clone());
            }
            match items.entry(key) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(secret.to_vec());
                    Ok(())
                }
                std::collections::hash_map::Entry::Occupied(_) => {
                    Err(KeychainFailure::AlreadyExists)
                }
            }
        }

        fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, KeychainFailure> {
            Ok(self
                .items
                .lock()
                .unwrap()
                .get(&(service.to_string(), account.to_string()))
                .cloned())
        }

        fn delete(&self, service: &str, account: &str) -> Result<(), KeychainFailure> {
            self.items
                .lock()
                .unwrap()
                .remove(&(service.to_string(), account.to_string()));
            Ok(())
        }
    }

    const NEW: &str = "dev.tablex.app";
    const OLD: &str = "dev.databasestudio.app";

    fn store_over(fake: &FakeKeychain) -> KeychainSecretStore {
        KeychainSecretStore::new(NEW)
            .with_legacy_services(&[OLD])
            .with_backend(fake.clone())
    }

    #[test]
    fn default_store_reads_the_previous_service() {
        assert_eq!(KEYCHAIN_SERVICE, NEW);
        assert_eq!(LEGACY_KEYCHAIN_SERVICES, &[OLD]);
        let store = KeychainSecretStore::default();
        assert_eq!(store.service, NEW);
        assert_eq!(store.legacy_services, vec![OLD.to_string()]);
    }

    #[test]
    fn a_legacy_secret_moves_to_the_current_service_on_first_read() {
        let fake = FakeKeychain::default();
        fake.insert(OLD, "profile:1:db_auth", "old-pw");
        let store = store_over(&fake);

        let secret = store.get("profile:1:db_auth").unwrap().unwrap();
        assert_eq!(secret.expose(), "old-pw");
        assert!(fake.has(NEW, "profile:1:db_auth"));
        assert!(!fake.has(OLD, "profile:1:db_auth"));

        // A fresh store (next launch) finds it under the current service.
        let again = store_over(&fake).get("profile:1:db_auth").unwrap().unwrap();
        assert_eq!(again.expose(), "old-pw");
    }

    #[test]
    fn a_failed_copy_keeps_the_legacy_secret_and_still_returns_it() {
        let fake = FakeKeychain {
            failing_service: Some(NEW.to_string()),
            ..FakeKeychain::default()
        };
        fake.insert(OLD, "profile:1:db_auth", "old-pw");
        let store = store_over(&fake);

        let secret = store.get("profile:1:db_auth").unwrap().unwrap();
        assert_eq!(secret.expose(), "old-pw");
        assert!(fake.has(OLD, "profile:1:db_auth"));
        assert!(!fake.has(NEW, "profile:1:db_auth"));
    }

    #[test]
    fn migration_preserves_a_concurrently_saved_password() {
        let fake = FakeKeychain {
            saved_during_migration: Some(b"new-pw".to_vec()),
            ..FakeKeychain::default()
        };
        let handle = "profile:1:db_auth";
        fake.insert(OLD, handle, "old-pw");
        let store = store_over(&fake);

        assert_eq!(store.get(handle).unwrap().unwrap().expose(), "new-pw");
        assert_eq!(fake.get(NEW, handle).unwrap().unwrap(), b"new-pw");
    }

    #[test]
    fn the_current_service_wins_over_a_leftover_legacy_item() {
        let fake = FakeKeychain::default();
        fake.insert(NEW, "profile:1:db_auth", "new-pw");
        fake.insert(OLD, "profile:1:db_auth", "old-pw");
        let store = store_over(&fake);

        assert_eq!(
            store.get("profile:1:db_auth").unwrap().unwrap().expose(),
            "new-pw"
        );
        assert!(fake.has(OLD, "profile:1:db_auth"));
    }

    #[test]
    fn deleting_a_secret_clears_current_and_legacy_services() {
        let fake = FakeKeychain::default();
        fake.insert(NEW, "profile:1:db_auth", "new-pw");
        fake.insert(OLD, "profile:1:db_auth", "old-pw");
        let store = store_over(&fake);

        store.delete("profile:1:db_auth").unwrap();
        assert!(!fake.has(NEW, "profile:1:db_auth"));
        assert!(!fake.has(OLD, "profile:1:db_auth"));
        assert!(store.get("profile:1:db_auth").unwrap().is_none());
    }

    #[test]
    fn a_missing_secret_stays_missing() {
        let fake = FakeKeychain::default();
        assert!(
            store_over(&fake)
                .get("profile:9:db_auth")
                .unwrap()
                .is_none()
        );
    }

    /// Exercises the real login Keychain with throwaway services; run with `--ignored`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn live_keychain_moves_a_legacy_item() {
        let suffix = std::process::id();
        let new = format!("dev.tablex.test-current-{suffix}");
        let old = format!("dev.tablex.test-legacy-{suffix}");
        let account = "profile:live-test:db_auth";
        SystemKeychain.set(&old, account, b"live-test-pw").unwrap();

        let store = KeychainSecretStore::new(new.clone()).with_legacy_services(&[old.as_str()]);
        let secret = store.get(account).unwrap().unwrap();
        let moved = SystemKeychain.get(&new, account).unwrap().is_some();
        let left = SystemKeychain.get(&old, account).unwrap().is_some();
        store.delete(account).unwrap();

        assert_eq!(secret.expose(), "live-test-pw");
        assert!(moved, "copied to the current service");
        assert!(!left, "removed from the legacy service");
        assert!(SystemKeychain.get(&new, account).unwrap().is_none());
    }

    #[test]
    fn memory_secret_store_lifecycle_and_redaction() {
        let store = MemorySecretStore::new();
        let secret = SecretString::new("top-secret-password");
        assert_eq!(format!("{secret:?}"), "[REDACTED]");
        assert_eq!(format!("{secret}"), "[REDACTED]");

        store.put_ephemeral("profile:1:db_auth", &secret).unwrap();
        let loaded = store.get("profile:1:db_auth").unwrap().unwrap();
        assert_eq!(loaded.expose(), "top-secret-password");

        store.delete("profile:1:db_auth").unwrap();
        assert!(store.get("profile:1:db_auth").unwrap().is_none());
    }

    #[test]
    fn deleting_a_profile_removes_its_saved_secrets_only() {
        let store = MemorySecretStore::new();
        let mut profile = ConnectionProfile::new_network(
            "orders-db",
            EngineKind::Postgres,
            "db.example.com",
            5432,
            "orders",
            "app",
            Environment::Staging,
        );
        profile.auth_secret_ref = Some(profile.secret_handle());
        profile.transport.hops = vec![TransportHop::Ssh {
            host: "bastion.example.com".into(),
            port: 22,
            username: "ubuntu".into(),
            identity_file: None,
            use_agent: true,
            passphrase_secret_ref: Some("profile:ssh:passphrase".into()),
            password_secret_ref: None,
        }];
        let other = ConnectionProfile::new_sqlite("local", "/tmp/a.sqlite3".into());

        let secret = SecretString::new("pw");
        store
            .put_persistent(&profile.secret_handle(), &secret)
            .unwrap();
        store
            .put_persistent("profile:ssh:passphrase", &secret)
            .unwrap();
        store
            .put_persistent(&other.secret_handle(), &secret)
            .unwrap();

        assert_eq!(
            profile_secret_handles(&profile),
            vec![
                profile.secret_handle(),
                "profile:ssh:passphrase".to_string()
            ]
        );
        delete_profile_secrets(&store, &profile).unwrap();
        assert!(store.get(&profile.secret_handle()).unwrap().is_none());
        assert!(store.get("profile:ssh:passphrase").unwrap().is_none());
        assert!(store.get(&other.secret_handle()).unwrap().is_some());

        // Deleting again is not an error: nothing is left to remove.
        delete_profile_secrets(&store, &profile).unwrap();
    }

    #[test]
    fn a_custom_secret_reference_also_clears_the_default_handle() {
        let mut profile = ConnectionProfile::new_sqlite("local", "/tmp/a.sqlite3".into());
        profile.auth_secret_ref = Some("custom:handle".into());
        let handles = profile_secret_handles(&profile);
        assert_eq!(handles[0], "custom:handle");
        assert_eq!(handles[1], format!("profile:{}:db_auth", profile.id));
    }
}

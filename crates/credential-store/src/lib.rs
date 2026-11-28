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

pub const KEYCHAIN_SERVICE: &str = "dev.databasestudio.app";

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

/// Production macOS Keychain store with an ephemeral in-memory layer for unremembered passwords.
pub struct KeychainSecretStore {
    service: String,
    ephemeral: MemorySecretStore,
}

impl KeychainSecretStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            ephemeral: MemorySecretStore::new(),
        }
    }
}

impl Default for KeychainSecretStore {
    fn default() -> Self {
        Self::new(KEYCHAIN_SERVICE)
    }
}

impl SecretStore for KeychainSecretStore {
    fn put_persistent(&self, handle: &str, secret: &SecretString) -> AppResult<()> {
        #[cfg(target_os = "macos")]
        {
            security_framework::passwords::set_generic_password(
                &self.service,
                handle,
                secret.expose().as_bytes(),
            )
            .map_err(|e| {
                AppError::new(
                    ErrorCategory::PermissionDenied,
                    "Unable to store credential in macOS Keychain",
                )
                .with_detail(format!("Keychain error code: {}", e.code()))
                .with_remediation(
                    "Check macOS Keychain Access permissions for Database Studio, or uncheck 'Remember password' to use session-only memory.",
                )
            })?;
            // Also keep fresh copy in ephemeral cache for the active session
            self.ephemeral.put_ephemeral(handle, secret)?;
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (handle, secret);
            Err(AppError::unsupported(
                "Persistent Keychain storage is only implemented for macOS",
            ))
        }
    }

    fn get(&self, handle: &str) -> AppResult<Option<SecretString>> {
        if let Some(ephemeral) = self.ephemeral.get(handle)? {
            return Ok(Some(ephemeral));
        }
        #[cfg(target_os = "macos")]
        {
            match security_framework::passwords::get_generic_password(&self.service, handle) {
                Ok(bytes) => {
                    let text = String::from_utf8(bytes).map_err(|_| {
                        AppError::local_storage("Keychain secret was not valid UTF-8")
                    })?;
                    Ok(Some(SecretString::new(text)))
                }
                Err(e) if e.code() == -25300 => Ok(None), // errSecItemNotFound
                Err(e) => Err(AppError::new(
                    ErrorCategory::PermissionDenied,
                    "Unable to read credential from macOS Keychain",
                )
                .with_detail(format!("Keychain error code: {}", e.code()))
                .with_remediation(
                    "Unlock your macOS login Keychain or grant Database Studio access when prompted.",
                )),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(None)
        }
    }

    fn delete(&self, handle: &str) -> AppResult<()> {
        self.ephemeral.delete(handle)?;
        #[cfg(target_os = "macos")]
        {
            match security_framework::passwords::delete_generic_password(&self.service, handle) {
                Ok(()) => Ok(()),
                Err(e) if e.code() == -25300 => Ok(()), // errSecItemNotFound
                Err(e) => Err(AppError::new(
                    ErrorCategory::PermissionDenied,
                    "Unable to delete credential from macOS Keychain",
                )
                .with_detail(format!("Keychain error code: {}", e.code()))),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(())
        }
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

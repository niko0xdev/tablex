//! Writes offscreen PNG previews of the shell to the directory given as the first
//! argument (default `target/previews`). Uses a throwaway local state database and an
//! in-memory secret store, so it never touches the user's profiles or Keychain.
//!
//! `cargo run -p ds-desktop-ui --features preview --example previews -- <out-dir>`

use ds_credential_store::MemorySecretStore;
use ds_engine::AppServices;
use ds_local_storage::LocalRepository;
use std::path::PathBuf;
use std::sync::Arc;

fn main() {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/previews"));
    let state = tempfile::tempdir().expect("temporary state directory");
    let repo = Arc::new(
        LocalRepository::open_at(state.path().join("state.sqlite3")).expect("local state"),
    );
    let services = AppServices::from_parts(repo, Arc::new(MemorySecretStore::new()));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("tokio runtime");
    match ds_desktop_ui::capture_previews(services, rt.handle().clone(), &out) {
        Ok(files) => {
            for f in files {
                println!("{}", f.display());
            }
        }
        Err(e) => {
            eprintln!("preview capture failed: {e}");
            std::process::exit(1);
        }
    }
}

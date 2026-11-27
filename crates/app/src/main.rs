//! Database Studio — Production macOS ARM64 composition root.

use ds_desktop_ui::launch_desktop_app;
use ds_diagnostics::{DEFAULT_BUNDLE_ID, init_logging};
use ds_domain::ToolchainSupervisor;
use ds_engine::AppServices;
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("Database Studio {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let _log_guard = match init_logging(DEFAULT_BUNDLE_ID) {
        Ok(g) => Some(g),
        Err(e) => {
            eprintln!("Warning: unable to initialize rotating file logs: {e}");
            None
        }
    };

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .thread_name("ds-async")
        .build()
        .expect("Failed to create Tokio runtime");

    let services = AppServices::bootstrap_production()
        .expect("Failed to initialize Database Studio local services");

    if args.iter().any(|a| a == "--self-check") {
        run_self_check(&rt, &services);
        return;
    }

    let tokio_handle = rt.handle().clone();
    let services_shutdown = services.clone();
    launch_desktop_app(services, tokio_handle);

    // Guarantee reverse-order cleanup of all active DB sessions and supervised helpers on exit.
    rt.block_on(async move {
        services_shutdown.shutdown().await;
    });
}

fn run_self_check(rt: &tokio::runtime::Runtime, services: &Arc<AppServices>) {
    println!("Database Studio {} — Self-Check", env!("CARGO_PKG_VERSION"));
    println!("State DB: {}", services.repo.path().display());

    let profiles = services.repo.list_profiles().unwrap_or_default();
    let settings = services.repo.load_settings().unwrap_or_default();
    println!(
        "Saved profiles: {} | Strict Prod RO: {}",
        profiles.len(),
        settings.strict_prod_readonly
    );

    let helpers = rt.block_on(async { services.toolchain.detect_all().await });
    for h in helpers {
        println!(
            "  helper {:24} installed={:<5} verified={:<5} version={}",
            h.helper_id,
            h.installed,
            h.verified,
            h.detected_version.as_deref().unwrap_or("—")
        );
    }
    rt.block_on(async {
        services.shutdown().await;
    });
    println!("Self-check completed cleanly.");
}

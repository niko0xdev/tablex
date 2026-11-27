//! Transport engine: strict TLS verification, official helper supervision,
//! atomic loopback port forwarding (SSH, SOCKS5, Kubernetes, AWS SSM, GCP Cloud SQL/IAP, Azure Bastion),
//! and reference-counted tunnel leases.

pub mod provider;
pub mod supervisor;
pub mod tls;
pub mod toolchain;

pub use provider::DefaultTransportProvider;
pub use supervisor::{SupervisedTunnel, reserve_loopback_port};
pub use tls::build_rustls_client_config;
pub use toolchain::{DefaultToolchainSupervisor, pinned_helper_manifests};

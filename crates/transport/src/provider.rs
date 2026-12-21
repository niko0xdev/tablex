//! Transport provider implementing reference-counted tunnel leases across all P0 transports:
//! Direct, SSH, SOCKS5 (in-process async relay with remote DNS), Kubernetes port-forward,
//! AWS SSM, GCP Cloud SQL Auth Proxy, GCP IAP (+ SSH), and Azure Bastion (+ SSH).

use async_trait::async_trait;
use ds_domain::{
    AppError, AppResult, ErrorCategory, TransportHop, TransportPlan, TransportProvider, TunnelLease,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::copy_bidirectional;
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio_socks::tcp::Socks5Stream;
use uuid::Uuid;

use crate::supervisor::{SupervisedTunnel, reserve_loopback_port, spawn_helper_tunnel};
use crate::toolchain::DefaultToolchainSupervisor;

struct ActiveLease {
    lease: TunnelLease,
    tunnels: Vec<SupervisedTunnel>,
}

pub struct DefaultTransportProvider {
    toolchain: Arc<DefaultToolchainSupervisor>,
    leases: Mutex<HashMap<Uuid, ActiveLease>>,
}

impl DefaultTransportProvider {
    pub fn new(toolchain: Arc<DefaultToolchainSupervisor>) -> Self {
        Self {
            toolchain,
            leases: Mutex::new(HashMap::new()),
        }
    }

    fn plan_fingerprint(plan: &TransportPlan, principal: &str) -> String {
        let payload = serde_json::to_string(&(plan, principal)).unwrap_or_default();
        hex::encode(Sha256::digest(payload.as_bytes()))
    }

    async fn start_socks5_relay(
        proxy_host: &str,
        proxy_port: u16,
        username: Option<String>,
        remote_host: String,
        remote_port: u16,
    ) -> AppResult<(u16, SupervisedTunnel)> {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|e| {
                AppError::new(
                    ErrorCategory::NetworkUnreachable,
                    format!("Failed to bind local SOCKS5 loopback relay: {e}"),
                )
            })?;
        let local_port = listener
            .local_addr()
            .map_err(|e| AppError::new(ErrorCategory::NetworkUnreachable, e.to_string()))?
            .port();
        let proxy_addr = format!("{proxy_host}:{proxy_port}");
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    accepted = listener.accept() => {
                        let Ok((mut inbound, _)) = accepted else { break; };
                        let p_addr = proxy_addr.clone();
                        let r_host = remote_host.clone();
                        let user = username.clone();
                        tokio::spawn(async move {
                            let target = (r_host.as_str(), remote_port);
                            let outbound = if let Some(u) = user {
                                Socks5Stream::connect_with_password(p_addr.as_str(), target, &u, "").await
                            } else {
                                Socks5Stream::connect(p_addr.as_str(), target).await
                            };
                            if let Ok(mut out) = outbound {
                                let _ = copy_bidirectional(&mut inbound, &mut out).await;
                            }
                        });
                    }
                }
            }
        });

        Ok((
            local_port,
            SupervisedTunnel::InProcessRelay { shutdown: Some(tx) },
        ))
    }

    async fn start_hop(
        &self,
        hop: &TransportHop,
        dest_host: &str,
        dest_port: u16,
        timeout: Duration,
    ) -> AppResult<(String, u16, SupervisedTunnel, Option<String>)> {
        match hop {
            TransportHop::Direct => Ok((
                dest_host.to_string(),
                dest_port,
                SupervisedTunnel::Direct,
                None,
            )),
            TransportHop::Socks5 {
                proxy_host,
                proxy_port,
                username,
                ..
            } => {
                let (local_port, tunnel) = Self::start_socks5_relay(
                    proxy_host,
                    *proxy_port,
                    username.clone(),
                    dest_host.to_string(),
                    dest_port,
                )
                .await?;
                Ok(("127.0.0.1".to_string(), local_port, tunnel, None))
            }
            TransportHop::Ssh {
                host,
                port,
                username,
                identity_file,
                ..
            } => {
                let ssh_bin = self.toolchain.resolve_binary("ssh").ok_or_else(|| {
                    AppError::new(
                        ErrorCategory::HelperMissing,
                        "OpenSSH client (/usr/bin/ssh) not found",
                    )
                })?;
                let local_port = reserve_loopback_port()?;
                let mut args = vec![
                    "-N".to_string(),
                    "-o".to_string(),
                    "BatchMode=yes".to_string(),
                    "-o".to_string(),
                    "ExitOnForwardFailure=yes".to_string(),
                    "-o".to_string(),
                    "StrictHostKeyChecking=yes".to_string(),
                    "-o".to_string(),
                    "ServerAliveInterval=30".to_string(),
                    "-p".to_string(),
                    port.to_string(),
                    "-L".to_string(),
                    format!("127.0.0.1:{local_port}:{dest_host}:{dest_port}"),
                ];
                if let Some(key) = identity_file {
                    args.push("-i".to_string());
                    args.push(key.display().to_string());
                }
                args.push(format!("{username}@{host}"));
                let tunnel = spawn_helper_tunnel(
                    "ssh",
                    &ssh_bin,
                    &args,
                    &HashMap::new(),
                    local_port,
                    timeout,
                )
                .await?;
                Ok(("127.0.0.1".to_string(), local_port, tunnel, None))
            }
            TransportHop::KubernetesPortForward {
                kubeconfig_path,
                context,
                namespace,
                target,
                remote_port,
            } => {
                let kubectl = self.toolchain.resolve_binary("kubectl").ok_or_else(|| {
                    AppError::new(ErrorCategory::HelperMissing, "kubectl binary not found")
                        .with_remediation("Install kubectl (`brew install kubernetes-cli`) to use Kubernetes port-forwarding.")
                })?;
                let local_port = reserve_loopback_port()?;
                let mut args = Vec::new();
                if let Some(kc) = kubeconfig_path {
                    args.push("--kubeconfig".to_string());
                    args.push(kc.display().to_string());
                }
                if let Some(ctx) = context.as_deref().filter(|s| !s.is_empty()) {
                    args.push("--context".to_string());
                    args.push(ctx.to_string());
                }
                args.extend([
                    "-n".to_string(),
                    namespace.clone(),
                    "port-forward".to_string(),
                    "--address".to_string(),
                    "127.0.0.1".to_string(),
                    target.clone(),
                    format!("{local_port}:{remote_port}"),
                ]);
                let tunnel = spawn_helper_tunnel(
                    "kubectl",
                    &kubectl,
                    &args,
                    &HashMap::new(),
                    local_port,
                    timeout,
                )
                .await?;
                Ok(("127.0.0.1".to_string(), local_port, tunnel, None))
            }
            TransportHop::AwsSsm {
                aws_profile,
                region,
                target_instance_id,
                ..
            } => {
                let aws = self.toolchain.resolve_binary("aws").ok_or_else(|| {
                    AppError::new(ErrorCategory::HelperMissing, "AWS CLI v2 (`aws`) not found")
                        .with_remediation(
                            "Install official AWS CLI v2 to use AWS SSM port forwarding.",
                        )
                })?;
                if self
                    .toolchain
                    .resolve_binary("session-manager-plugin")
                    .is_none()
                {
                    return Err(AppError::new(
                        ErrorCategory::HelperMissing,
                        "AWS Session Manager Plugin (`session-manager-plugin`) not found",
                    )
                    .with_remediation(if cfg!(target_arch = "x86_64") {
                        "Install the official AWS Session Manager Plugin for macOS (Intel)."
                    } else {
                        "Install the official AWS Session Manager Plugin for Apple Silicon."
                    }));
                }
                let local_port = reserve_loopback_port()?;
                let params_json = serde_json::json!({
                    "host": [dest_host],
                    "portNumber": [dest_port.to_string()],
                    "localPortNumber": [local_port.to_string()],
                })
                .to_string();
                let mut args = vec![
                    "ssm".to_string(),
                    "start-session".to_string(),
                    "--target".to_string(),
                    target_instance_id.clone(),
                    "--region".to_string(),
                    region.clone(),
                    "--document-name".to_string(),
                    "AWS-StartPortForwardingSessionToRemoteHost".to_string(),
                    "--parameters".to_string(),
                    params_json,
                ];
                if let Some(p) = aws_profile.as_deref().filter(|s| !s.is_empty()) {
                    args.push("--profile".to_string());
                    args.push(p.to_string());
                }
                let tunnel =
                    spawn_helper_tunnel("aws", &aws, &args, &HashMap::new(), local_port, timeout)
                        .await?;
                Ok(("127.0.0.1".to_string(), local_port, tunnel, None))
            }
            TransportHop::GcpCloudSqlProxy {
                instance_connection_name,
                private_ip,
                auto_iam_authn,
                ..
            } => {
                let proxy = self.toolchain.resolve_binary("cloud-sql-proxy").ok_or_else(|| {
                    AppError::new(
                        ErrorCategory::HelperMissing,
                        "Official Cloud SQL Auth Proxy (`cloud-sql-proxy`) not found",
                    )
                    .with_remediation(
                        "Install Cloud SQL Auth Proxy v2 (`brew install cloud-sql-proxy`) from Google Cloud.",
                    )
                })?;
                let local_port = reserve_loopback_port()?;
                let mut args = vec![
                    "--address".to_string(),
                    "127.0.0.1".to_string(),
                    "--port".to_string(),
                    local_port.to_string(),
                ];
                if *private_ip {
                    args.push("--private-ip".to_string());
                }
                if *auto_iam_authn {
                    args.push("--auto-iam-authn".to_string());
                }
                args.push(instance_connection_name.clone());
                let tunnel = spawn_helper_tunnel(
                    "cloud-sql-proxy",
                    &proxy,
                    &args,
                    &HashMap::new(),
                    local_port,
                    timeout,
                )
                .await?;
                let boundary_note = Some(
                    "Local loopback leg to Cloud SQL Auth Proxy; proxy encrypts & authenticates upstream to Cloud SQL (requires routed VPC access for --private-ip).".to_string(),
                );
                Ok(("127.0.0.1".to_string(), local_port, tunnel, boundary_note))
            }
            TransportHop::GcpIapTunnel {
                project,
                zone,
                instance_name,
                remote_port,
                ..
            } => {
                let gcloud = self.toolchain.resolve_binary("gcloud").ok_or_else(|| {
                    AppError::new(
                        ErrorCategory::HelperMissing,
                        "Google Cloud CLI (`gcloud`) not found",
                    )
                    .with_remediation("Install official Google Cloud CLI to use GCP IAP tunneling.")
                })?;
                let local_port = reserve_loopback_port()?;
                let args = vec![
                    "compute".to_string(),
                    "start-iap-tunnel".to_string(),
                    instance_name.clone(),
                    remote_port.to_string(),
                    "--project".to_string(),
                    project.clone(),
                    "--zone".to_string(),
                    zone.clone(),
                    "--local-host-port".to_string(),
                    format!("127.0.0.1:{local_port}"),
                ];
                let tunnel = spawn_helper_tunnel(
                    "gcloud",
                    &gcloud,
                    &args,
                    &HashMap::new(),
                    local_port,
                    timeout,
                )
                .await?;
                Ok(("127.0.0.1".to_string(), local_port, tunnel, None))
            }
            TransportHop::AzureBastion {
                subscription_id,
                resource_group,
                bastion_name,
                target_resource_id,
                remote_port,
                ..
            } => {
                let az = self.toolchain.resolve_binary("az").ok_or_else(|| {
                    AppError::new(ErrorCategory::HelperMissing, "Azure CLI (`az`) not found")
                        .with_remediation("Install official Azure CLI (`brew install azure-cli`) to use Azure Bastion tunneling.")
                })?;
                let local_port = reserve_loopback_port()?;
                let mut args = vec![
                    "network".to_string(),
                    "bastion".to_string(),
                    "tunnel".to_string(),
                    "--name".to_string(),
                    bastion_name.clone(),
                    "--resource-group".to_string(),
                    resource_group.clone(),
                    "--target-resource-id".to_string(),
                    target_resource_id.clone(),
                    "--resource-port".to_string(),
                    remote_port.to_string(),
                    "--port".to_string(),
                    local_port.to_string(),
                ];
                if let Some(sub) = subscription_id.as_deref().filter(|s| !s.is_empty()) {
                    args.push("--subscription".to_string());
                    args.push(sub.to_string());
                }
                let tunnel =
                    spawn_helper_tunnel("az", &az, &args, &HashMap::new(), local_port, timeout)
                        .await?;
                Ok(("127.0.0.1".to_string(), local_port, tunnel, None))
            }
        }
    }
}

#[async_trait]
impl TransportProvider for DefaultTransportProvider {
    fn validate(&self, plan: &TransportPlan) -> AppResult<()> {
        plan.validate()
    }

    async fn acquire(
        &self,
        plan: &TransportPlan,
        principal: &str,
        generation: u64,
    ) -> AppResult<TunnelLease> {
        plan.validate()?;
        let fingerprint = Self::plan_fingerprint(plan, principal);

        // Reuse healthy existing lease ONLY if fingerprint (including principal + target + route) matches
        {
            let mut map = self.leases.lock().await;
            for active in map.values_mut() {
                if active.lease.plan_fingerprint == fingerprint
                    && active.tunnels.iter_mut().all(SupervisedTunnel::is_alive)
                {
                    active.lease.refcount += 1;
                    return Ok(active.lease.clone());
                }
            }
        }

        let timeout = Duration::from_secs(plan.timeout_secs.clamp(5, 120));
        let mut tunnels = Vec::new();
        let (bound_host, bound_port, boundary_note) = if plan.hops.len() == 2 {
            // Two-hop chain: hop[0] (IAP or Azure Bastion) exposes VM SSH on loopback, hop[1] (SSH) forwards to DB
            let (mid_host, mid_port, t1, _) = self
                .start_hop(
                    &plan.hops[0],
                    &plan.original_host,
                    plan.original_port,
                    timeout,
                )
                .await?;
            tunnels.push(t1);
            let hop2 = match &plan.hops[1] {
                TransportHop::Ssh {
                    username,
                    identity_file,
                    use_agent,
                    passphrase_secret_ref,
                    password_secret_ref,
                    ..
                } => TransportHop::Ssh {
                    host: mid_host,
                    port: mid_port,
                    username: username.clone(),
                    identity_file: identity_file.clone(),
                    use_agent: *use_agent,
                    passphrase_secret_ref: passphrase_secret_ref.clone(),
                    password_secret_ref: password_secret_ref.clone(),
                },
                other => other.clone(),
            };
            match self
                .start_hop(&hop2, &plan.original_host, plan.original_port, timeout)
                .await
            {
                Ok((h, p, t2, note)) => {
                    tunnels.push(t2);
                    (h, p, note)
                }
                Err(e) => {
                    // Cleanup hop 1 in reverse order
                    for mut t in tunnels.into_iter().rev() {
                        t.stop().await;
                    }
                    return Err(e);
                }
            }
        } else {
            let (h, p, t, note) = self
                .start_hop(
                    &plan.hops[0],
                    &plan.original_host,
                    plan.original_port,
                    timeout,
                )
                .await?;
            tunnels.push(t);
            (h, p, note)
        };

        let lease = TunnelLease {
            id: Uuid::new_v4(),
            plan_fingerprint: fingerprint,
            principal: principal.to_string(),
            bound_host,
            bound_port,
            original_host: plan.original_host.clone(),
            original_port: plan.original_port,
            generation,
            refcount: 1,
            tls_boundary_note: boundary_note,
            expires_at: None,
        };

        let mut map = self.leases.lock().await;
        map.insert(
            lease.id,
            ActiveLease {
                lease: lease.clone(),
                tunnels,
            },
        );
        Ok(lease)
    }

    async fn health(&self, lease_id: Uuid) -> AppResult<bool> {
        let mut map = self.leases.lock().await;
        if let Some(active) = map.get_mut(&lease_id) {
            Ok(active.tunnels.iter_mut().all(SupervisedTunnel::is_alive))
        } else {
            Ok(false)
        }
    }

    async fn release(&self, lease_id: Uuid) -> AppResult<()> {
        let to_stop = {
            let mut map = self.leases.lock().await;
            if let Some(active) = map.get_mut(&lease_id) {
                if active.lease.refcount > 1 {
                    active.lease.refcount -= 1;
                    None
                } else {
                    map.remove(&lease_id)
                }
            } else {
                None
            }
        };

        if let Some(active) = to_stop {
            for mut t in active.tunnels.into_iter().rev() {
                t.stop().await;
            }
        }
        Ok(())
    }

    async fn release_all(&self) {
        let drained: Vec<ActiveLease> = {
            let mut map = self.leases.lock().await;
            map.drain().map(|(_, v)| v).collect()
        };
        for active in drained {
            for mut t in active.tunnels.into_iter().rev() {
                t.stop().await;
            }
        }
    }
}

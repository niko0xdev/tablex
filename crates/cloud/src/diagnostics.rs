//! Staged end-to-end connectivity diagnostics:
//! Helper availability -> Cloud identity -> Target validation -> Tunnel/Network -> TLS -> DB Auth -> Safe Query.

use chrono::Utc;
use ds_db_drivers::DriverRegistry;
use ds_diagnostics::redact;
use ds_domain::{
    AuthMethod, CloudAccount, ConnectionProfile, DiagnosticReport, DiagnosticStageKind,
    DiagnosticStageResult, ResolvedEndpoint, SecretString, StageOutcome, TlsMode,
    ToolchainSupervisor, TransportHop, TransportProvider,
};
use ds_transport::{DefaultToolchainSupervisor, DefaultTransportProvider};
use std::sync::Arc;
use std::time::Instant;

use crate::CloudRegistry;

fn required_helpers(profile: &ConnectionProfile) -> Vec<&'static str> {
    let mut helpers = Vec::new();
    for hop in &profile.transport.hops {
        match hop {
            TransportHop::Direct | TransportHop::Socks5 { .. } => {}
            TransportHop::Ssh { .. } => helpers.push("ssh"),
            TransportHop::KubernetesPortForward { .. } => helpers.push("kubectl"),
            TransportHop::AwsSsm { .. } => {
                helpers.push("aws");
                helpers.push("session-manager-plugin");
            }
            TransportHop::GcpCloudSqlProxy { .. } => helpers.push("cloud-sql-proxy"),
            TransportHop::GcpIapTunnel { .. } => helpers.push("gcloud"),
            TransportHop::AzureBastion { .. } => helpers.push("az"),
        }
    }
    match profile.auth_method {
        AuthMethod::AwsRdsIam => helpers.push("aws"),
        AuthMethod::GcpCloudSqlIam => helpers.push("gcloud"),
        AuthMethod::AzureEntra => helpers.push("az"),
        AuthMethod::None | AuthMethod::Password => {}
    }
    helpers.sort_unstable();
    helpers.dedup();
    helpers
}

#[allow(clippy::too_many_arguments)]
pub async fn run_staged_diagnostics(
    profile: &ConnectionProfile,
    cloud_account: Option<&CloudAccount>,
    explicit_secret: Option<&SecretString>,
    toolchain: &Arc<DefaultToolchainSupervisor>,
    transport: &Arc<DefaultTransportProvider>,
    clouds: &Arc<CloudRegistry>,
    drivers: &Arc<DriverRegistry>,
) -> DiagnosticReport {
    let mut stages = Vec::new();
    let mut notes = Vec::new();

    // Stage 1: Helper availability
    let t0 = Instant::now();
    let needed = required_helpers(profile);
    if needed.is_empty() {
        stages.push(DiagnosticStageResult {
            stage: DiagnosticStageKind::HelperAvailability,
            title: "Helper Availability".to_string(),
            outcome: StageOutcome::Skipped,
            duration_ms: t0.elapsed().as_millis() as u64,
            summary: "No external helper binaries required for this profile.".to_string(),
            remediation: None,
        });
    } else {
        let mut missing = Vec::new();
        let mut found = Vec::new();
        for h in needed {
            let st = toolchain.detect_helper(h).await;
            if st.installed && st.verified {
                found.push(format!(
                    "{h} ({})",
                    st.detected_version.unwrap_or_else(|| "ok".to_string())
                ));
            } else {
                missing.push(format!("{h}: {}", st.notes));
            }
        }
        if missing.is_empty() {
            stages.push(DiagnosticStageResult {
                stage: DiagnosticStageKind::HelperAvailability,
                title: "Helper Availability".to_string(),
                outcome: StageOutcome::Passed,
                duration_ms: t0.elapsed().as_millis() as u64,
                summary: format!("Verified helpers: {}", found.join(", ")),
                remediation: None,
            });
        } else {
            stages.push(DiagnosticStageResult {
                stage: DiagnosticStageKind::HelperAvailability,
                title: "Helper Availability".to_string(),
                outcome: StageOutcome::Failed,
                duration_ms: t0.elapsed().as_millis() as u64,
                summary: format!("Missing or unverified helpers: {}", missing.join("; ")),
                remediation: Some(
                    "Install required official helpers in Settings → Tools.".to_string(),
                ),
            });
            return DiagnosticReport {
                generated_at: Utc::now(),
                profile_name: profile.name.clone(),
                engine: profile.engine.display_name().to_string(),
                transport_summary: profile.transport.summary(),
                stages,
                redacted_notes: notes,
            };
        }
    }

    // Stage 2: Cloud identity
    let t1 = Instant::now();
    let mut principal_label = "local".to_string();
    if let Some(acc) = cloud_account {
        match clouds.resolve_identity(acc).await {
            Ok(info) => {
                principal_label = info.principal.clone();
                stages.push(DiagnosticStageResult {
                    stage: DiagnosticStageKind::CloudIdentity,
                    title: "Cloud Identity".to_string(),
                    outcome: StageOutcome::Passed,
                    duration_ms: t1.elapsed().as_millis() as u64,
                    summary: format!(
                        "Authenticated as {} via {}",
                        redact(&info.principal),
                        info.auth_source
                    ),
                    remediation: None,
                });
            }
            Err(e) => {
                stages.push(DiagnosticStageResult {
                    stage: DiagnosticStageKind::CloudIdentity,
                    title: "Cloud Identity".to_string(),
                    outcome: StageOutcome::Failed,
                    duration_ms: t1.elapsed().as_millis() as u64,
                    summary: redact(&e.message),
                    remediation: e.remediation,
                });
                return DiagnosticReport {
                    generated_at: Utc::now(),
                    profile_name: profile.name.clone(),
                    engine: profile.engine.display_name().to_string(),
                    transport_summary: profile.transport.summary(),
                    stages,
                    redacted_notes: notes,
                };
            }
        }
    } else {
        stages.push(DiagnosticStageResult {
            stage: DiagnosticStageKind::CloudIdentity,
            title: "Cloud Identity".to_string(),
            outcome: StageOutcome::Skipped,
            duration_ms: t1.elapsed().as_millis() as u64,
            summary: "No cloud account bound to this connection.".to_string(),
            remediation: None,
        });
    }

    // Stage 3: Target validation
    let t2 = Instant::now();
    if let Err(e) = profile.validate() {
        stages.push(DiagnosticStageResult {
            stage: DiagnosticStageKind::DiscoveryOrTarget,
            title: "Target Validation".to_string(),
            outcome: StageOutcome::Failed,
            duration_ms: t2.elapsed().as_millis() as u64,
            summary: redact(&e.message),
            remediation: e.remediation,
        });
        return DiagnosticReport {
            generated_at: Utc::now(),
            profile_name: profile.name.clone(),
            engine: profile.engine.display_name().to_string(),
            transport_summary: profile.transport.summary(),
            stages,
            redacted_notes: notes,
        };
    }
    stages.push(DiagnosticStageResult {
        stage: DiagnosticStageKind::DiscoveryOrTarget,
        title: "Target Validation".to_string(),
        outcome: StageOutcome::Passed,
        duration_ms: t2.elapsed().as_millis() as u64,
        summary: if profile.engine.is_file_based() {
            format!(
                "SQLite file target: {}",
                profile
                    .sqlite_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            )
        } else {
            format!(
                "Target {}:{} ({})",
                profile.host, profile.port, profile.database
            )
        },
        remediation: None,
    });

    // Stage 4: Network / Tunnel
    let t3 = Instant::now();
    let (endpoint, lease_id) = if profile.engine.is_file_based() {
        stages.push(DiagnosticStageResult {
            stage: DiagnosticStageKind::NetworkOrTunnel,
            title: "Network & Tunnel".to_string(),
            outcome: StageOutcome::Skipped,
            duration_ms: t3.elapsed().as_millis() as u64,
            summary: "Local SQLite file does not use network transport.".to_string(),
            remediation: None,
        });
        (
            ResolvedEndpoint {
                dial_host: "localhost".to_string(),
                dial_port: 0,
                original_host: "localhost".to_string(),
                original_port: 0,
                tls_boundary_note: None,
                lease_id: None,
            },
            None,
        )
    } else {
        match transport
            .acquire(&profile.transport, &principal_label, 0)
            .await
        {
            Ok(lease) => {
                if let Some(ref note) = lease.tls_boundary_note {
                    notes.push(note.clone());
                }
                stages.push(DiagnosticStageResult {
                    stage: DiagnosticStageKind::NetworkOrTunnel,
                    title: "Network & Tunnel".to_string(),
                    outcome: StageOutcome::Passed,
                    duration_ms: t3.elapsed().as_millis() as u64,
                    summary: format!(
                        "Endpoint ready at {}:{} (original DNS preserved: {}:{})",
                        lease.bound_host,
                        lease.bound_port,
                        lease.original_host,
                        lease.original_port
                    ),
                    remediation: None,
                });
                let ep = ResolvedEndpoint {
                    dial_host: lease.bound_host,
                    dial_port: lease.bound_port,
                    original_host: lease.original_host,
                    original_port: lease.original_port,
                    tls_boundary_note: lease.tls_boundary_note,
                    lease_id: Some(lease.id),
                };
                (ep, Some(lease.id))
            }
            Err(e) => {
                stages.push(DiagnosticStageResult {
                    stage: DiagnosticStageKind::NetworkOrTunnel,
                    title: "Network & Tunnel".to_string(),
                    outcome: StageOutcome::Failed,
                    duration_ms: t3.elapsed().as_millis() as u64,
                    summary: redact(&e.message),
                    remediation: e.remediation.or(e.detail),
                });
                return DiagnosticReport {
                    generated_at: Utc::now(),
                    profile_name: profile.name.clone(),
                    engine: profile.engine.display_name().to_string(),
                    transport_summary: profile.transport.summary(),
                    stages,
                    redacted_notes: notes,
                };
            }
        }
    };

    // Stage 5: TLS Policy check
    let t4 = Instant::now();
    if profile.engine.is_file_based() {
        stages.push(DiagnosticStageResult {
            stage: DiagnosticStageKind::TlsVerification,
            title: "TLS Policy".to_string(),
            outcome: StageOutcome::Skipped,
            duration_ms: t4.elapsed().as_millis() as u64,
            summary: "Not applicable for local SQLite files.".to_string(),
            remediation: None,
        });
    } else if profile.tls_policy.mode == TlsMode::Disable {
        stages.push(DiagnosticStageResult {
            stage: DiagnosticStageKind::TlsVerification,
            title: "TLS Policy".to_string(),
            outcome: StageOutcome::Warning,
            duration_ms: t4.elapsed().as_millis() as u64,
            summary: "TLS is explicitly disabled for this profile.".to_string(),
            remediation: Some("Enable VerifyFull TLS for non-local databases.".to_string()),
        });
    } else if profile.tls_policy.mode == TlsMode::LoopbackProxy {
        stages.push(DiagnosticStageResult {
            stage: DiagnosticStageKind::TlsVerification,
            title: "TLS Policy".to_string(),
            outcome: StageOutcome::Passed,
            duration_ms: t4.elapsed().as_millis() as u64,
            summary: "Loopback leg to encrypted cloud proxy (Cloud SQL Auth Proxy).".to_string(),
            remediation: None,
        });
    } else {
        match ds_transport::build_rustls_client_config(&profile.tls_policy) {
            Ok(_) => stages.push(DiagnosticStageResult {
                stage: DiagnosticStageKind::TlsVerification,
                title: "TLS Policy".to_string(),
                outcome: StageOutcome::Passed,
                duration_ms: t4.elapsed().as_millis() as u64,
                summary: format!(
                    "{} (SNI hostname: {})",
                    profile.tls_policy.mode.status_label(),
                    profile
                        .tls_policy
                        .server_name_override
                        .as_deref()
                        .unwrap_or(&endpoint.original_host)
                ),
                remediation: None,
            }),
            Err(e) => {
                stages.push(DiagnosticStageResult {
                    stage: DiagnosticStageKind::TlsVerification,
                    title: "TLS Policy".to_string(),
                    outcome: StageOutcome::Failed,
                    duration_ms: t4.elapsed().as_millis() as u64,
                    summary: redact(&e.message),
                    remediation: e.remediation,
                });
                if let Some(lid) = lease_id {
                    let _ = transport.release(lid).await;
                }
                return DiagnosticReport {
                    generated_at: Utc::now(),
                    profile_name: profile.name.clone(),
                    engine: profile.engine.display_name().to_string(),
                    transport_summary: profile.transport.summary(),
                    stages,
                    redacted_notes: notes,
                };
            }
        }
    }

    // Stage 6: Database Auth & Connect
    let t5 = Instant::now();
    let dynamic_secret = match profile.auth_method {
        AuthMethod::AwsRdsIam | AuthMethod::GcpCloudSqlIam | AuthMethod::AzureEntra => {
            if let Some(acc) = cloud_account {
                match clouds.obtain_db_token(acc, profile).await {
                    Ok(tok) => Some(tok),
                    Err(e) => {
                        stages.push(DiagnosticStageResult {
                            stage: DiagnosticStageKind::DatabaseAuth,
                            title: "Database Authentication".to_string(),
                            outcome: StageOutcome::Failed,
                            duration_ms: t5.elapsed().as_millis() as u64,
                            summary: redact(&e.message),
                            remediation: e.remediation,
                        });
                        if let Some(lid) = lease_id {
                            let _ = transport.release(lid).await;
                        }
                        return DiagnosticReport {
                            generated_at: Utc::now(),
                            profile_name: profile.name.clone(),
                            engine: profile.engine.display_name().to_string(),
                            transport_summary: profile.transport.summary(),
                            stages,
                            redacted_notes: notes,
                        };
                    }
                }
            } else {
                None
            }
        }
        _ => None,
    };

    let effective_secret = dynamic_secret.as_ref().or(explicit_secret);
    let session = match drivers.get(profile.engine) {
        Ok(driver) => match driver.connect(profile, &endpoint, effective_secret).await {
            Ok(s) => {
                stages.push(DiagnosticStageResult {
                    stage: DiagnosticStageKind::DatabaseAuth,
                    title: "Database Authentication".to_string(),
                    outcome: StageOutcome::Passed,
                    duration_ms: t5.elapsed().as_millis() as u64,
                    summary: format!(
                        "Connected to {} ({:?})",
                        profile.engine.display_name(),
                        s.readonly_enforcement()
                    ),
                    remediation: None,
                });
                s
            }
            Err(e) => {
                stages.push(DiagnosticStageResult {
                    stage: DiagnosticStageKind::DatabaseAuth,
                    title: "Database Authentication".to_string(),
                    outcome: StageOutcome::Failed,
                    duration_ms: t5.elapsed().as_millis() as u64,
                    summary: redact(&e.message),
                    remediation: e.remediation.or(e.detail),
                });
                if let Some(lid) = lease_id {
                    let _ = transport.release(lid).await;
                }
                return DiagnosticReport {
                    generated_at: Utc::now(),
                    profile_name: profile.name.clone(),
                    engine: profile.engine.display_name().to_string(),
                    transport_summary: profile.transport.summary(),
                    stages,
                    redacted_notes: notes,
                };
            }
        },
        Err(e) => {
            stages.push(DiagnosticStageResult {
                stage: DiagnosticStageKind::DatabaseAuth,
                title: "Database Authentication".to_string(),
                outcome: StageOutcome::Failed,
                duration_ms: t5.elapsed().as_millis() as u64,
                summary: redact(&e.message),
                remediation: None,
            });
            if let Some(lid) = lease_id {
                let _ = transport.release(lid).await;
            }
            return DiagnosticReport {
                generated_at: Utc::now(),
                profile_name: profile.name.clone(),
                engine: profile.engine.display_name().to_string(),
                transport_summary: profile.transport.summary(),
                stages,
                redacted_notes: notes,
            };
        }
    };

    // Stage 7: Safe read-only probe query (`SELECT 1`)
    let t6 = Instant::now();
    match session.ping().await {
        Ok(()) => stages.push(DiagnosticStageResult {
            stage: DiagnosticStageKind::SafeQuery,
            title: "Safe Probe Query".to_string(),
            outcome: StageOutcome::Passed,
            duration_ms: t6.elapsed().as_millis() as u64,
            summary: "Verified database responsiveness with safe probe (SELECT 1).".to_string(),
            remediation: None,
        }),
        Err(e) => stages.push(DiagnosticStageResult {
            stage: DiagnosticStageKind::SafeQuery,
            title: "Safe Probe Query".to_string(),
            outcome: StageOutcome::Failed,
            duration_ms: t6.elapsed().as_millis() as u64,
            summary: redact(&e.message),
            remediation: e.remediation,
        }),
    }

    // Reverse-order cleanup: close DB session first, then release tunnel lease.
    let _ = session.close().await;
    if let Some(lid) = lease_id {
        let _ = transport.release(lid).await;
    }

    DiagnosticReport {
        generated_at: Utc::now(),
        profile_name: profile.name.clone(),
        engine: profile.engine.display_name().to_string(),
        transport_summary: profile.transport.summary(),
        stages,
        redacted_notes: notes,
    }
}

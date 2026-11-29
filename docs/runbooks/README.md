# TableX — Operations & Troubleshooting Runbooks

## 1. Cloud Auth Expiry
- **AWS SSO**: Run `aws sso login --profile <profile>` or click **Verify / Re-authenticate** in **Cloud Accounts**. Existing DB sessions remain open while tokens are freshly signed per new physical connection.
- **GCP**: TableX distinguishes `gcloud CLI` login from Application Default Credentials (ADC). If Cloud SQL Auth Proxy reports missing ADC, run `gcloud auth application-default login`.
- **Azure**: Run `az login --tenant <tenant-id>`. TableX requests tokens scoped strictly to `https://ossrdbms-aad.database.windows.net`, never generic ARM tokens.

## 2. Missing Official Helper Binaries
TableX never bundles full cloud CLIs or runs arbitrary `curl | sh`. Install official Apple Silicon helpers:
- AWS CLI v2: `brew install awscli`
- AWS Session Manager Plugin: official Apple Silicon `.pkg` from AWS docs
- Google Cloud CLI: official installer from `cloud.google.com/sdk`
- Cloud SQL Auth Proxy v2: `brew install cloud-sql-proxy`
- Azure CLI: `brew install azure-cli`
- Kubernetes CLI: `brew install kubernetes-cli`

## 3. Private Cloud Topology Prerequisites
- **AWS SSM**: Target EC2/managed node must have SSM Agent online (`PingStatus=Online`), IAM permissions `ssm:StartSession`/`ssm:TerminateSession`, and VPC routing + Security Group egress to the RDS endpoint.
- **GCP Cloud SQL Private IP**: `cloud-sql-proxy --private-ip` encrypts and authenticates the Cloud SQL protocol but does **not** create a VPC route. Use an active VPN/Interconnect or **GCP IAP Tunnel → SSH Relay** through a VM inside the VPC.
- **Azure Bastion**: Requires Standard/Premium Bastion SKU with **Native Client Support** enabled, plus SSH access to a VM that resolves Private DNS and reaches the Flexible Server private endpoint.

## 4. SSH Host Key Verification Failures
TableX runs OpenSSH with `-o StrictHostKeyChecking=yes`. If a remote host key changed, connections fail closed (`ErrorCategory::HostKey`). Verify the host fingerprint out-of-band before updating `~/.ssh/known_hosts`.

## 5. Orphan Proxy Cleanup & Local State Recovery
- TableX isolates all supervised helper subprocesses in dedicated Unix process groups and terminates them cleanly on disconnect or quit.
- Local state lives at `~/Library/Application Support/dev.tablex.app/state.sqlite3` (`0600`). Pre-migration backups are written as `state.sqlite3.bak.v<N>`.
- Logs live at `~/Library/Logs/dev.tablex.app/` (daily rotation, max 7 files, all secrets redacted).
- **Uninstall cleanup**: Delete `/Applications/TableX.app`, `~/Library/Application Support/dev.tablex.app`, `~/Library/Logs/dev.tablex.app`, and remove any saved entries for service `dev.tablex.app` in macOS Keychain Access.

## Local agents

Use the [local agent troubleshooting guide](local-agents.md) for CLI detection, sign-in, planning, and query failures.

## Public releases

Follow the [open-source release runbook](open-source-release.md) to check the source, prepare the signed preview, and verify the released download.

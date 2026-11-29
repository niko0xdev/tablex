//! Run in a fresh test process so another driver cannot initialise rustls first.

#[test]
fn mysql_tls_can_select_its_provider_on_first_connection() {
    // mysql_async uses this builder when upgrading a connection to TLS.
    let _config = rustls::ClientConfig::builder()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
}

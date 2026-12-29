//! One place for outgoing requests: a generic user agent and the system's certificate store.

use anyhow::{Result, bail};
use std::time::Duration;

pub fn agent(secs: u64) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(secs)))
        .http_status_as_error(false)
        .user_agent("sic")
        .tls_config(tls)
        .build()
        .into()
}

pub fn get(url: &str) -> Result<Vec<u8>> {
    let mut r = agent(300).get(url).call()?;
    if r.status().as_u16() != 200 {
        bail!("HTTP {} from {url}", r.status().as_u16());
    }
    Ok(r.body_mut().with_config().limit(400 << 20).read_to_vec()?)
}

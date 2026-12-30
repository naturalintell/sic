//! One place for outgoing requests: a generic user agent and the system's certificate store.
//! The browser build has no network of its own: web/sic.js answers a read of `/net/<address>`, or refuses it.

#[cfg(not(target_family = "wasm"))]
mod imp {
    use anyhow::{Result, bail};
    use std::time::Duration;

    pub use ureq::Agent;

    pub fn agent(secs: u64) -> Agent {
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
}

#[cfg(target_family = "wasm")]
mod imp {
    use anyhow::{Context, Result, bail};

    pub type Agent = ();
    pub fn agent(_secs: u64) -> Agent {}

    /// The status and the body of a reply.
    pub fn ask(url: &str) -> Result<(u16, String)> {
        let name: String = url
            .bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'_' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect();
        let s = std::fs::read_to_string(format!("/net/{name}"))
            .ok()
            .context("no network here")?;
        let (status, body) = s.split_once('\n').context("unreadable reply")?;
        Ok((status.parse()?, body.into()))
    }
    pub fn get(url: &str) -> Result<Vec<u8>> {
        match ask(url)? {
            (200, b) => Ok(b.into_bytes()),
            (s, _) => bail!("HTTP {s} from {url}"),
        }
    }
}

#[cfg(target_family = "wasm")]
pub use imp::ask;
pub use imp::{Agent, agent, get};

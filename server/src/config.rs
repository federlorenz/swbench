use anyhow::{bail, Context, Result};
use std::net::SocketAddr;

/// The server's settings. Each is an environment variable, so that Docker can
/// set it; README.md lists them.
pub struct Config {
    pub database_url: String,
    pub listen: SocketAddr,
    /// The address people type into their browser.
    pub address: String,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Self::read(|name| std::env::var(name).ok().filter(|text| !text.is_empty()))
    }

    fn read(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let address = get("WORKBENCH_ADDRESS").unwrap_or_else(|| "http://localhost:8080".into());
        if !address.starts_with("http://") && !address.starts_with("https://") {
            bail!("WORKBENCH_ADDRESS must start with http:// or https://");
        }
        Ok(Self {
            database_url: get("DATABASE_URL")
                .context("DATABASE_URL is not set: it says where the database is")?,
            listen: get("WORKBENCH_LISTEN")
                .unwrap_or_else(|| "127.0.0.1:8080".into())
                .parse()
                .context("WORKBENCH_LISTEN must be an address and a port, like 127.0.0.1:8080")?,
            address,
        })
    }

    /// Whether the browser may be told to send the sign-in cookie over HTTPS
    /// alone.
    pub fn secure(&self) -> bool {
        self.address.starts_with("https://")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(pairs: &[(&str, &str)]) -> Result<Config> {
        Config::read(|name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn only_the_database_has_to_be_set() {
        assert!(read(&[]).is_err());
        let config = read(&[("DATABASE_URL", "postgres://localhost/x")]).unwrap();
        assert!(!config.secure());
        assert!(config.listen.ip().is_loopback());
    }

    #[test]
    fn an_https_address_makes_the_cookie_https_only() {
        let url = ("DATABASE_URL", "postgres://localhost/x");
        assert!(
            read(&[url, ("WORKBENCH_ADDRESS", "https://lab.example.org")])
                .unwrap()
                .secure()
        );
        assert!(read(&[url, ("WORKBENCH_ADDRESS", "lab.example.org")]).is_err());
    }
}

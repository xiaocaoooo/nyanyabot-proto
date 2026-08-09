use std::io::{self, Write};

use rand::RngCore;
use serde::{Deserialize, Serialize};

/// Wire protocol version exchanged during plugin readiness handshake.
pub const PROTOCOL_VERSION: &str = "nyanyabot.plugin.v1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Readiness {
    pub protocol_version: String,
    /// Address in `127.0.0.1:port` form.
    pub addr: String,
    /// Hex-encoded 32-byte random token.
    pub token: String,
}

impl Readiness {
    pub fn new(addr: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION.to_string(),
            addr: addr.into(),
            token: token.into(),
        }
    }

    pub fn to_json_line(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    pub fn parse_line(line: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(line.trim())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(format!(
                "unsupported protocol_version: {} (want {})",
                self.protocol_version, PROTOCOL_VERSION
            ));
        }
        if self.addr.trim().is_empty() {
            return Err("empty readiness addr".into());
        }
        if self.token.len() != 64 || !self.token.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("token must be 32-byte hex (64 chars)".into());
        }
        Ok(())
    }
}

/// Generate a random 32-byte token encoded as lowercase hex (64 chars).
pub fn generate_token() -> String {
    let mut buf = [0u8; 32];
    rand::rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

/// Write a single readiness JSON line to stdout. All other logs must go to stderr.
pub fn write_readiness(readiness: &Readiness) -> io::Result<()> {
    let line = readiness
        .to_json_line()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut out = io::stdout().lock();
    writeln!(out, "{line}")?;
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readiness_roundtrip_and_validate() {
        let token = generate_token();
        assert_eq!(token.len(), 64);
        let r = Readiness::new("127.0.0.1:1234", token.clone());
        let line = r.to_json_line().unwrap();
        let parsed = Readiness::parse_line(&line).unwrap();
        assert_eq!(parsed, r);
        assert!(parsed.validate().is_ok());
    }

    #[test]
    fn readiness_rejects_bad_token_or_version() {
        let mut r = Readiness::new("127.0.0.1:1", "abcd");
        assert!(r.validate().is_err());
        r.token = "a".repeat(64);
        r.protocol_version = "nope".into();
        assert!(r.validate().is_err());
    }
}

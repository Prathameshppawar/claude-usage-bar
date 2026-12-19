//! The one network request: Anthropic's usage endpoint, asked the same way as the Plasma widget.
//!
//! The token goes only to the fixed URL below. Redirects are not followed, so it cannot be carried
//! to another host. Nothing here logs or stores the token or the request.

use crate::usage::{Live, LiveAnswer};
use std::sync::Arc;
use std::time::Duration;

pub const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
pub const USER_AGENT: &str = concat!("claude-usage-bar-windows/", env!("CARGO_PKG_VERSION"));

#[derive(Default)]
pub struct HttpLive;

impl Live for HttpLive {
    fn check(&mut self, token: &str) -> LiveAnswer {
        // Windows' own TLS (SChannel) through native-tls: no bundled certificates to go stale.
        let Ok(tls) = native_tls::TlsConnector::new() else {
            return LiveAnswer::Offline;
        };
        let agent = ureq::AgentBuilder::new()
            .tls_connector(Arc::new(tls))
            .redirects(0)
            .timeout(Duration::from_secs(10))
            .try_proxy_from_env(true) // like Python's urllib: HTTPS_PROXY if set
            .build();
        let result = agent
            .get(USAGE_URL)
            .set("Authorization", &format!("Bearer {token}"))
            .set("anthropic-beta", "oauth-2025-04-20")
            .set("Accept", "application/json")
            .set("User-Agent", USER_AGENT)
            .call();
        match result {
            Ok(response) if response.status() / 100 == 2 => match response.into_json() {
                Ok(body) => LiveAnswer::Body(body),
                Err(_) => LiveAnswer::Offline,
            },
            // A redirect or another surprise: treat it like a failed check.
            Ok(response) => LiveAnswer::Status {
                code: response.status(),
                retry_after: None,
            },
            Err(ureq::Error::Status(code, response)) => LiveAnswer::Status {
                code,
                retry_after: response.header("Retry-After").map(str::to_owned),
            },
            Err(ureq::Error::Transport(_)) => LiveAnswer::Offline,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn token_goes_only_to_anthropic() {
        assert!(super::USAGE_URL.starts_with("https://api.anthropic.com/"));
    }
}

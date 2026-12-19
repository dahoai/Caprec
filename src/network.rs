use std::net::IpAddr;

use ureq::http::Uri;

pub fn validate_url(value: &str) -> Result<(), String> {
    validate_url_with_policy(value, false)
}

/// Speech endpoints may also use HTTP over Tailscale's CGNAT IPv4 range. Tailscale carries that
/// traffic inside its encrypted tailnet; keep this exception out of chat and object-storage URLs.
pub fn validate_speech_url(value: &str) -> Result<(), String> {
    validate_url_with_policy(value, true)
}

fn validate_url_with_policy(value: &str, allow_tailscale: bool) -> Result<(), String> {
    let uri = value.trim().parse::<Uri>().map_err(|e| format!("invalid URL: {e}"))?;
    let scheme = uri.scheme_str().ok_or("URL must start with http:// or https://")?;
    let host = uri.host().ok_or("URL must include a host")?;
    if scheme.eq_ignore_ascii_case("https") {
        return Ok(());
    }

    let host = host.trim_start_matches('[').trim_end_matches(']');
    let ip = host.parse::<IpAddr>().ok();
    let loopback = host.eq_ignore_ascii_case("localhost") || ip.is_some_and(|ip| ip.is_loopback());
    let tailscale = allow_tailscale && ip.is_some_and(is_tailscale_ipv4);
    if scheme.eq_ignore_ascii_case("http") && (loopback || tailscale) {
        Ok(())
    } else if allow_tailscale {
        Err("use HTTPS for remote endpoints; HTTP is allowed for localhost and Tailscale IPv4 addresses (100.64.0.0/10) on speech services".into())
    } else {
        Err("use HTTPS for remote endpoints; plain HTTP is allowed only for localhost".into())
    }
}

fn is_tailscale_ipv4(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => (u32::from(ip) & 0xffc0_0000) == 0x6440_0000,
        IpAddr::V6(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{validate_speech_url, validate_url};

    #[test]
    fn allows_https_and_local_http_only() {
        for url in [
            "https://speech.example.com/v1",
            "http://localhost:8890/v1",
            "http://127.0.0.1:9000",
            "http://[::1]:9000",
        ] {
            assert!(validate_url(url).is_ok(), "{url}");
        }
        assert!(validate_url("http://speech.example.com/v1").is_err());
        assert!(validate_url("file:///etc/passwd").is_err());
        assert!(validate_url("speech.example.com").is_err());
    }

    #[test]
    fn allows_http_to_tailscale_only_for_speech_services() {
        for url in [
            "http://100.64.0.1:8890/v1",
            "http://100.94.82.94:8890/v1",
            "http://100.127.255.254:8890/v1",
        ] {
            assert!(validate_speech_url(url).is_ok(), "{url}");
            assert!(validate_url(url).is_err(), "general endpoint accepted {url}");
        }
        for url in [
            "http://100.63.255.255:8890/v1",
            "http://100.128.0.1:8890/v1",
            "http://192.168.1.20:8890/v1",
            "http://speech.example.com/v1",
        ] {
            assert!(validate_speech_url(url).is_err(), "{url}");
        }
    }
}

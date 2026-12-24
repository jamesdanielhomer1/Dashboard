//! Which web addresses are ours. This blocks requests that another website makes for you.

use std::net::IpAddr;

/// Splits a `Host` header into its name and optional port.
fn split_host(host: &str) -> Option<(&str, Option<u16>)> {
    let (name, rest) = if let Some(after) = host.strip_prefix('[') {
        let (inside, rest) = after.split_once(']')?;
        (inside, rest)
    } else {
        let end = host.find(':').unwrap_or(host.len());
        host.split_at(end)
    };
    if name.is_empty() {
        return None;
    }
    match rest.strip_prefix(':') {
        Some(port) => Some((name, Some(port.parse().ok()?))),
        None if rest.is_empty() => Some((name, None)),
        None => None,
    }
}

/// Whether a `Host` header names this server: an IP address, `localhost`, the server's own
/// name (alone or followed by `.local` or `.lan`), or a name from the settings file.
///
/// Any other name could be a website that points itself at this server's address.
pub fn host_is_ours(host: &str, hostname: &str, extra_names: &[String]) -> bool {
    let Some((name, _)) = split_host(host) else {
        return false;
    };
    let is = |other: &str| !other.is_empty() && name.eq_ignore_ascii_case(other);
    name.parse::<IpAddr>().is_ok()
        || is("localhost")
        || is(hostname)
        || (!hostname.is_empty()
            && (is(&format!("{hostname}.local")) || is(&format!("{hostname}.lan"))))
        || extra_names.iter().any(|extra| is(extra))
}

/// Whether an `Origin` header is the same place as the `Host` header. Only HTTPS counts.
pub fn origin_matches(origin: &str, host: &str) -> bool {
    let Some(from) = origin.strip_prefix("https://") else {
        return false;
    };
    match (split_host(from), split_host(host)) {
        (Some((a, a_port)), Some((b, b_port))) => {
            a.eq_ignore_ascii_case(b) && a_port.unwrap_or(443) == b_port.unwrap_or(443)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_hosts() {
        let extra = vec!["dash.example.com".to_string()];
        for ours in [
            "192.0.2.4:8443",
            "[2001:db8::1]:8443",
            "[::1]",
            "localhost",
            "localhost:8443",
            "box:8443",
            "BOX.local",
            "box.lan:8443",
            "dash.example.com",
        ] {
            assert!(host_is_ours(ours, "box", &extra), "{ours}");
        }
        for other in [
            "",
            ":8443",
            "evil.example",
            "box.evil.example",
            "localhost.evil.example",
            "evil.example:8443",
            "box:port",
            "[::1",
            "[::1]x",
        ] {
            assert!(!host_is_ours(other, "box", &extra), "{other}");
        }
    }

    #[test]
    fn an_unknown_hostname_matches_nothing() {
        assert!(!host_is_ours(".local", "", &[]));
        assert!(!host_is_ours(".lan", "", &[]));
        assert!(!host_is_ours("", "", &[String::new()]));
    }

    #[test]
    fn origins() {
        assert!(origin_matches("https://box:8443", "box:8443"));
        assert!(origin_matches("https://Box", "box:443"));
        assert!(origin_matches("https://box:443", "box"));
        assert!(origin_matches("https://[::1]:8443", "[::1]:8443"));
        for (origin, host) in [
            ("http://box:8443", "box:8443"),
            ("https://box:8444", "box:8443"),
            ("https://box", "box:8443"),
            ("https://evil.example:8443", "box:8443"),
            ("https://box:8443.evil.example", "box:8443"),
            ("https://box:8443/", "box:8443"),
            ("null", "box:8443"),
            ("", "box:8443"),
            ("https://", ""),
        ] {
            assert!(!origin_matches(origin, host), "{origin} {host}");
        }
    }
}

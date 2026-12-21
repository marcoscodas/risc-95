use crate::config::WebConfig;

// Host of an http(s) URL, lowercased, without userinfo, port or trailing dot.
pub fn host_of(url: &str) -> Option<String> {
    let rest = strip_web_scheme(url)?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let host = if host_port.starts_with('[') {
        &host_port[..=host_port.find(']')?]
    } else {
        host_port.split(':').next()?
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

fn strip_web_scheme(url: &str) -> Option<&str> {
    ["https://", "http://"].into_iter().find_map(|scheme| {
        let head = url.get(..scheme.len())?;
        head.eq_ignore_ascii_case(scheme).then(|| &url[scheme.len()..])
    })
}

// True when host is a listed site or a subdomain of one.
pub fn is_video_host(host: &str, sites: &[String]) -> bool {
    sites.iter().any(|site| {
        let site = site.trim_start_matches('.').to_ascii_lowercase();
        !site.is_empty() && (host == site || host.ends_with(&format!(".{site}")))
    })
}

// Browser command for a URL. Non-URLs and other hosts use the default browser.
pub fn browser_for<'a>(url: &str, cfg: &'a WebConfig) -> &'a [String] {
    let video = host_of(url).is_some_and(|host| is_video_host(&host, &cfg.video_sites));
    if video {
        cfg.video_browser.as_slice()
    } else {
        cfg.default_browser.as_slice()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_extraction() {
        assert_eq!(host_of("https://www.youtube.com/watch?v=x").as_deref(), Some("www.youtube.com"));
        assert_eq!(host_of("HTTPS://M.YouTube.com:443/x").as_deref(), Some("m.youtube.com"));
        assert_eq!(host_of("https://user:pw@vimeo.com/1").as_deref(), Some("vimeo.com"));
        assert_eq!(host_of("https://example.org#frag").as_deref(), Some("example.org"));
        assert_eq!(host_of("https://example.org./").as_deref(), Some("example.org"));
        assert_eq!(host_of("https://[::1]:8080/").as_deref(), Some("[::1]"));
    }

    #[test]
    fn non_urls_have_no_host() {
        assert_eq!(host_of("youtube.com/watch"), None);
        assert_eq!(host_of("file:///tmp/x.html"), None);
        assert_eq!(host_of("https:///path"), None);
        assert_eq!(host_of("https://"), None);
        assert_eq!(host_of("/usr/share/doc"), None);
    }

    #[test]
    fn video_sites_match_exact_and_subdomains() {
        let sites = WebConfig::default().video_sites;
        assert!(is_video_host("youtube.com", &sites));
        assert!(is_video_host("m.youtube.com", &sites));
        assert!(is_video_host("youtu.be", &sites));
        assert!(is_video_host("player.vimeo.com", &sites));
    }

    #[test]
    fn video_sites_do_not_match_lookalikes() {
        let sites = WebConfig::default().video_sites;
        assert!(!is_video_host("notyoutube.com", &sites));
        assert!(!is_video_host("youtube.com.evil.net", &sites));
        assert!(!is_video_host("example.org", &sites));
    }

    #[test]
    fn leading_dot_in_config_is_accepted() {
        assert!(is_video_host("go.twitch.tv", &[".twitch.tv".to_string()]));
    }

    #[test]
    fn browser_choice() {
        let cfg = WebConfig {
            default_browser: vec!["firefox".into()],
            video_browser: vec!["mpv".into(), "--fs".into()],
            video_sites: vec!["youtube.com".into()],
        };
        assert_eq!(browser_for("https://m.youtube.com/watch", &cfg), ["mpv", "--fs"]);
        assert_eq!(browser_for("https://example.org/", &cfg), ["firefox"]);
        assert_eq!(browser_for("not a url", &cfg), ["firefox"]);
    }
}

//! Liens partagés : extraction, plateforme, clé de dédoublonnage.
use regex::Regex;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("regex"))
}

/// Les apps partagent souvent « Regarde ça ! https://vm.tiktok.com/xxx/ » : on garde le lien.
pub fn extract(text: &str) -> Option<String> {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r#"(?i)https?://[^\s<>"']+"#).find(text).map(|m| m.as_str().trim_end_matches(|c| ".,;)!?»".contains(c)).to_string())
}

pub fn host(url: &str) -> String {
    url.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("").to_lowercase()
}

/// Une adresse à ne jamais visiter de soi-même : ce PC ou le réseau local (box, NAS…).
/// Les adresses de sites viennent de l'IA ou d'un lien partagé : elles ne doivent pas servir à atteindre la maison.
pub fn private_host(h: &str) -> bool {
    let h = h.trim_matches(['[', ']']).trim_end_matches('.').to_lowercase();
    !h.contains('.') || h.parse::<std::net::IpAddr>().is_ok() || [".localhost", ".local", ".lan", ".home", ".internal", ".home.arpa"].iter().any(|d| h.ends_with(d))
}

/// L'adresse désigne-t-elle un vrai site public, en http(s) ?
pub fn public_url(url: &str) -> bool {
    reqwest::Url::parse(url).ok().is_some_and(|u| matches!(u.scheme(), "http" | "https") && !private_host(u.host_str().unwrap_or("")))
}

/// Une adresse IP d'Internet, et pas de ce PC, de la maison ou de Tailscale.
pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            let shared = o[0] == 100 && (64..128).contains(&o[1]); // 100.64.0.0/10 : Tailscale, réseaux des opérateurs
            !(o[0] == 0 || v.is_loopback() || v.is_private() || v.is_link_local() || v.is_multicast() || v.is_broadcast() || shared)
        }
        IpAddr::V6(v) => {
            if let Some(v4) = v.to_ipv4_mapped() {
                return public_ip(IpAddr::V4(v4));
            }
            let s = v.segments();
            if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [a, b] = s[6].to_be_bytes(); // NAT64 : une adresse IPv4 rangée dans une IPv6
                let [c, d] = s[7].to_be_bytes();
                return public_ip(IpAddr::V4(Ipv4Addr::new(a, b, c, d)));
            }
            !(v.is_unspecified() || v.is_loopback() || v.is_multicast() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Cherche l'adresse d'un site en écartant celles du réseau local : un nom de domaine public peut être réglé exprès
/// pour pointer vers la maison. La vérification se fait à la connexion même, donc rien ne peut changer entre les deux.
pub struct PublicDns;

impl Resolve for PublicDns {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.filter(|a| public_ip(a.ip())).collect();
            if found.is_empty() {
                return Err(format!("{} pointe vers le réseau local : refusé", name.as_str()).into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

fn path(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or("");
    let after = rest.find('/').map(|i| &rest[i..]).unwrap_or("/");
    after.split(['?', '#']).next().unwrap_or("/").to_string()
}

fn query_param(url: &str, name: &str) -> Option<String> {
    let q = url.split('?').nth(1)?.split('#').next()?;
    q.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.to_string()))
}

/// Les plateformes de vidéos. Un autre lien (un site, un dépôt GitHub…) rejoint la boîte à outils.
const VIDEO_SITES: [&str; 14] = [
    "tiktok.com", "instagram.com", "youtube.com", "youtu.be", "twitter.com", "x.com", "facebook.com", "fb.watch",
    "linkedin.com", "reddit.com", "redd.it", "twitch.tv", "vimeo.com", "dailymotion.com",
];

fn on_site(h: &str, d: &str) -> bool {
    h == d || h.ends_with(&format!(".{d}"))
}

pub fn is_video(url: &str) -> bool {
    let h = host(url);
    VIDEO_SITES.iter().any(|d| on_site(&h, d))
}

pub fn platform(url: &str) -> String {
    let h = host(url);
    if on_site(&h, "x.com") {
        return "X".into(); // et pas netflix.com ou dropbox.com
    }
    for (k, n) in [
        ("tiktok", "TikTok"), ("instagram", "Instagram"), ("youtu", "YouTube"), ("twitter", "X"),
        ("facebook", "Facebook"), ("fb.watch", "Facebook"), ("linkedin", "LinkedIn"), ("reddit", "Reddit"), ("twitch", "Twitch"), ("vimeo", "Vimeo"),
    ] {
        if h.contains(k) {
            return n.to_string();
        }
    }
    let h = h.trim_start_matches("www.").to_string();
    if h.is_empty() { "Web".into() } else { h }
}

/// Clé de dédoublonnage : l'identifiant de la vidéo quand on le connaît.
pub fn key(url: &str) -> String {
    static TT: OnceLock<Regex> = OnceLock::new();
    static YT: OnceLock<Regex> = OnceLock::new();
    static IG: OnceLock<Regex> = OnceLock::new();
    let h = host(url);
    let h = h.trim_start_matches("www.").trim_start_matches("m.");
    let p = path(url);
    if h.contains("tiktok") {
        if let Some(c) = re(&TT, r"/video/(\d+)").captures(&p) {
            return format!("tiktok:{}", &c[1]);
        }
    }
    if h.contains("youtu") {
        if h == "youtu.be" {
            return format!("youtube:{}", p.trim_matches('/'));
        }
        if let Some(v) = query_param(url, "v") {
            return format!("youtube:{v}");
        }
        if let Some(c) = re(&YT, r"/(shorts|live|embed)/([\w-]+)").captures(&p) {
            return format!("youtube:{}", &c[2]);
        }
    }
    if h.contains("instagram") {
        if let Some(c) = re(&IG, r"/(reel|reels|p|tv)/([\w-]+)").captures(&p) {
            return format!("instagram:{}", &c[2]);
        }
    }
    format!("{}{}", h, p.trim_end_matches('/'))
}

/// Les liens courts TikTok changent à chaque partage : on suit la redirection pour trouver la vraie vidéo.
pub async fn resolve(http: &reqwest::Client, url: &str) -> String {
    let h = host(url);
    let short = h == "vm.tiktok.com" || h == "vt.tiktok.com" || (h.ends_with("tiktok.com") && path(url).starts_with("/t/"));
    if !short {
        return url.to_string();
    }
    match http.get(url).timeout(Duration::from_secs(5)).send().await {
        Ok(r) => r
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .filter(|l| l.starts_with("http"))
            .map(|l| l.to_string())
            .unwrap_or_else(|| url.to_string()),
        Err(_) => url.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuse_le_reseau_local() {
        for u in ["http://127.0.0.1:8765/", "http://192.168.1.1/", "http://[::1]/", "http://localhost/", "http://box/", "http://nas.local/", "http://2130706433/", "http://user@10.0.0.1/", "file:///c:/x", "javascript:alert(1)"] {
            assert!(!public_url(u), "{u}");
        }
        for u in ["https://github.com/a/b", "http://example.com", "https://sub.example.co.uk/x?y=1"] {
            assert!(public_url(u), "{u}");
        }
    }

    #[test]
    fn reconnait_les_adresses_locales() {
        for ip in [
            "127.0.0.1", "0.0.0.0", "10.1.2.3", "172.16.0.1", "172.31.255.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "100.127.0.1", "224.0.0.1",
            "255.255.255.255", "::", "::1", "fe80::1", "fd00::1", "ff02::1", "::ffff:192.168.1.1", "64:ff9b::c0a8:101",
        ] {
            assert!(!public_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "140.82.121.4", "172.32.0.1", "100.128.0.1", "2606:4700:4700::1111", "::ffff:1.1.1.1", "64:ff9b::101:101"] {
            assert!(public_ip(ip.parse().unwrap()), "{ip}");
        }
    }
}

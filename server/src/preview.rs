//! Link previews made by the server, so clients never open external pages.
//!
//! Safety: only http(s), only public addresses (no LAN, loopback, link-local…),
//! 5 s timeout, at most 512 KB of HTML and 2 MB of image, image re-encoded as a
//! small PNG thumbnail.

use s2m_proto::LinkPreview;
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::time::Duration;

const MAX_HTML: u64 = 512 * 1024;
const MAX_IMAGE: u64 = 2 * 1024 * 1024;
const THUMB_W: u32 = 360;

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_broadcast()
                || v.is_unspecified()
                || v.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1])) // CGNAT
                || o[0] >= 224)
        }
        IpAddr::V6(v) => {
            let s = v.segments();
            !(v.is_loopback()
                || v.is_unspecified()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80)
                && v.to_ipv4_mapped()
                    .map(|m| public_ip(IpAddr::V4(m)))
                    .unwrap_or(true)
        }
    }
}

/// Refuses URLs whose host resolves to a private or local address.
fn check_url(url: &str) -> Result<String, String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or("not http")?;
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
    if hostport.contains('@') {
        return Err("credentials in url".into());
    }
    let host = hostport
        .rsplit_once(':')
        .map(|(h, _)| h)
        .unwrap_or(hostport)
        .trim_matches(['[', ']']);
    let port = if url.starts_with("https") { 443 } else { 80 };
    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .collect();
    if addrs.is_empty() || addrs.iter().any(|a| !public_ip(a.ip())) {
        return Err("address not allowed".into());
    }
    Ok(host.to_lowercase())
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(5))
        .redirects(0) // each hop is checked by hand
        // the connection itself only goes to public addresses (no DNS tricks)
        .resolver(|addr: &str| -> std::io::Result<Vec<std::net::SocketAddr>> {
            let v: Vec<_> = addr
                .to_socket_addrs()?
                .filter(|a| public_ip(a.ip()))
                .collect();
            if v.is_empty() {
                Err(std::io::Error::other("address not allowed"))
            } else {
                Ok(v)
            }
        })
        .user_agent("SPEAK2MUCH-link-preview/1.0")
        .build()
}

/// GET with manual redirects (max 3), each target checked again.
fn get(url: &str) -> Result<(ureq::Response, String), String> {
    let a = agent();
    let mut u = url.to_string();
    for _ in 0..4 {
        check_url(&u)?;
        let r = a.get(&u).call();
        let resp = match r {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(e) => return Err(e.to_string()),
        };
        if (300..400).contains(&resp.status()) {
            let loc = resp
                .header("location")
                .ok_or("redirect without location")?
                .to_string();
            u = if loc.starts_with("http") {
                loc
            } else if let Some(stripped) = loc.strip_prefix('/') {
                let base: String = u.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
                format!("{base}/{stripped}")
            } else {
                return Err("odd redirect".into());
            };
            continue;
        }
        if resp.status() >= 400 {
            return Err(format!("HTTP {}", resp.status()));
        }
        return Ok((resp, u));
    }
    Err("too many redirects".into())
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        let after = &tag[at + name.len()..];
        let after_trim = after.trim_start();
        if let Some(v) = after_trim.strip_prefix('=') {
            let v = v.trim_start();
            let (q, body) = match v.chars().next() {
                Some(c @ ('"' | '\'')) => (c, &v[1..]),
                _ => (' ', v),
            };
            let end = body.find(q).unwrap_or(body.len());
            return Some(&body[..end]);
        }
        from = at + name.len();
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .trim()
        .to_string()
}

/// Reads `<meta property="og:…">`, `<title>` and `theme-color` from the head.
fn parse(
    html: &str,
) -> (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<[u8; 3]>,
) {
    let (mut title, mut desc, mut image, mut site, mut color) =
        (String::new(), String::new(), None, None, None);
    let head = &html[..html
        .to_ascii_lowercase()
        .find("</head>")
        .unwrap_or(html.len())];
    for tag in head
        .split('<')
        .filter(|t| t.len() > 4 && t[..4].eq_ignore_ascii_case("meta"))
    {
        let key = attr(tag, "property")
            .or_else(|| attr(tag, "name"))
            .unwrap_or("")
            .to_ascii_lowercase();
        let Some(val) = attr(tag, "content").map(unescape) else {
            continue;
        };
        match key.as_str() {
            "og:title" | "twitter:title" if title.is_empty() => title = val,
            "og:description" | "twitter:description" | "description" if desc.is_empty() => {
                desc = val
            }
            "og:image" | "og:image:url" | "twitter:image" if image.is_none() => image = Some(val),
            "og:site_name" if site.is_none() => site = Some(val),
            "theme-color" if color.is_none() => {
                let h = val.trim_start_matches('#');
                if h.len() == 6 {
                    if let Ok(v) = u32::from_str_radix(h, 16) {
                        color = Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]);
                    }
                }
            }
            _ => {}
        }
    }
    if title.is_empty() {
        let l = head.to_ascii_lowercase();
        if let (Some(a), Some(b)) = (l.find("<title"), l.find("</title>")) {
            if let Some(gt) = head[a..b].find('>') {
                title = unescape(&head[a + gt + 1..b]);
            }
        }
    }
    (title, desc, image, site, color)
}

/// Builds a preview for `url`. Returns the preview and, if any, the PNG thumbnail bytes.
pub fn fetch(url: &str) -> Result<(LinkPreview, Option<Vec<u8>>), String> {
    let (resp, final_url) = get(url)?;
    let ctype = resp
        .header("content-type")
        .unwrap_or("")
        .to_ascii_lowercase();
    let host = check_url(&final_url)?;
    let site_default = host.trim_start_matches("www.").to_string();
    if ctype.starts_with("image/") {
        let mut buf = vec![];
        resp.into_reader()
            .take(MAX_IMAGE)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        let thumb = thumbnail(&buf);
        return Ok((
            LinkPreview {
                url: url.into(),
                site: site_default,
                title: String::new(),
                description: String::new(),
                image: None,
                color: None,
            },
            thumb,
        ));
    }
    if !ctype.contains("html") {
        return Err("not a web page".into());
    }
    let mut buf = vec![];
    resp.into_reader()
        .take(MAX_HTML)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    let html = String::from_utf8_lossy(&buf);
    let (title, desc, image, site, color) = parse(&html);
    if title.is_empty() && desc.is_empty() {
        return Err("no title".into());
    }
    let thumb = image
        .map(|i| {
            if i.starts_with("//") {
                format!("https:{i}")
            } else if i.starts_with('/') {
                let base: String = final_url
                    .splitn(4, '/')
                    .take(3)
                    .collect::<Vec<_>>()
                    .join("/");
                format!("{base}{i}")
            } else {
                i
            }
        })
        .and_then(|i| {
            let (r, _) = get(&i).ok()?;
            let mut b = vec![];
            r.into_reader().take(MAX_IMAGE).read_to_end(&mut b).ok()?;
            thumbnail(&b)
        });
    Ok((
        LinkPreview {
            url: url.into(),
            site: site.unwrap_or(site_default).chars().take(60).collect(),
            title: title.chars().take(140).collect(),
            description: desc.chars().take(300).collect(),
            image: None,
            color,
        },
        thumb,
    ))
}

fn thumbnail(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > THUMB_W {
        img.thumbnail(THUMB_W, THUMB_W * 2)
    } else {
        img
    };
    let mut out = vec![];
    img.to_rgb8()
        .write_to(
            &mut std::io::Cursor::new(&mut out),
            image::ImageFormat::Jpeg,
        )
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocks_private() {
        assert!(check_url("http://127.0.0.1/").is_err());
        assert!(check_url("http://192.168.1.10/").is_err());
        assert!(check_url("http://10.0.0.1:8080/x").is_err());
        assert!(check_url("http://[::1]/").is_err());
        assert!(check_url("ftp://example.com").is_err());
        assert!(check_url("http://user@example.com/").is_err());
    }
    #[test]
    fn meta() {
        let h = r##"<html><head><title>Fallback</title><meta property="og:title" content="Big &amp; news">
        <meta name="description" content='Short text'><meta property="og:image" content="/i.png">
        <meta name="theme-color" content="#ff8800"></head><body></body></html>"##;
        let (t, d, i, _, c) = parse(h);
        assert_eq!(t, "Big & news");
        assert_eq!(d, "Short text");
        assert_eq!(i.as_deref(), Some("/i.png"));
        assert_eq!(c, Some([0xff, 0x88, 0x00]));
    }
}

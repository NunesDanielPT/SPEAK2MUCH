//! News for the bots' "News" box: Steam patch notes (`steam:730` or `steam:Game name`),
//! Google News on any words (`news:words`), or any RSS/Atom feed (`https://…`).

use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub text: String,
    pub link: String,
    /// for ordering: bigger = newer
    pub ts: i64,
}

fn get(url: &str) -> Result<String, String> {
    ureq::get(url)
        .set("User-Agent", "Mozilla/5.0 (SPEAK2MUCH news bot)")
        .timeout(Duration::from_secs(20))
        .call()
        .map_err(|e| e.to_string())?
        .into_string()
        .map_err(|e| e.to_string())
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn items(source: &str) -> Result<Vec<Item>, String> {
    let source = source.trim();
    if let Some(game) = source.strip_prefix("steam:") {
        let game = game.trim();
        let app = if game.chars().all(|c| c.is_ascii_digit()) {
            game.to_string()
        } else {
            steam_find(game)?
        };
        return steam(&app);
    }
    if let Some(words) = source.strip_prefix("news:") {
        let lang = std::env::var("S2M_NEWS_LANG").unwrap_or_else(|_| "pt-PT:PT".into());
        let (hl, gl) = lang.split_once(':').unwrap_or(("en-US", "US"));
        let url = format!(
            "https://news.google.com/rss/search?q={}&hl={hl}&gl={gl}&ceid={gl}:{}",
            enc(words.trim()),
            hl.split('-').next().unwrap_or("en")
        );
        return feed(&get(&url)?);
    }
    if source.starts_with("http://") || source.starts_with("https://") {
        return feed(&get(source)?);
    }
    Err("use steam:<number or name>, news:<words> or a feed link".into())
}

fn steam_find(name: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(&get(&format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
        enc(name)
    ))?)
    .map_err(|e| e.to_string())?;
    v["items"][0]["id"]
        .as_u64()
        .map(|i| i.to_string())
        .ok_or_else(|| format!("no Steam game called \"{name}\""))
}

fn steam(app: &str) -> Result<Vec<Item>, String> {
    let v: Value = serde_json::from_str(&get(&format!(
        "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={app}&count=5&maxlength=600&format=json"
    ))?)
    .map_err(|e| e.to_string())?;
    let list = v["appnews"]["newsitems"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Ok(list
        .iter()
        .map(|i| Item {
            id: i["gid"].as_str().unwrap_or_default().to_string(),
            title: clean(i["title"].as_str().unwrap_or_default(), 200),
            text: clean(i["contents"].as_str().unwrap_or_default(), 400),
            link: i["url"].as_str().unwrap_or_default().to_string(),
            ts: i["date"].as_i64().unwrap_or(0),
        })
        .collect())
}

/// RSS 2.0 or Atom, read without a full XML parser.
fn feed(xml: &str) -> Result<Vec<Item>, String> {
    let mut out = Vec::new();
    let blocks = split_blocks(xml, "item");
    let blocks = if blocks.is_empty() {
        split_blocks(xml, "entry")
    } else {
        blocks
    };
    let n = blocks.len() as i64;
    for (i, b) in blocks.iter().enumerate() {
        let title = tag_text(b, "title").unwrap_or_default();
        let link = tag_text(b, "link")
            .filter(|l| !l.trim().is_empty())
            .or_else(|| attr(b, "link", "href"))
            .unwrap_or_default();
        let text = tag_text(b, "description")
            .or_else(|| tag_text(b, "summary"))
            .or_else(|| tag_text(b, "content"))
            .unwrap_or_default();
        let id = tag_text(b, "guid")
            .or_else(|| tag_text(b, "id"))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if link.is_empty() {
                    title.clone()
                } else {
                    link.clone()
                }
            });
        out.push(Item {
            id: id.trim().to_string(),
            title: clean(&title, 200),
            text: clean(&text, 400),
            link: link.trim().to_string(),
            // feeds list the newest first
            ts: n - i as i64,
        });
    }
    if out.is_empty() {
        return Err("no news found at that address (is it an RSS feed?)".into());
    }
    out.truncate(10);
    Ok(out)
}

fn split_blocks(xml: &str, tag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        // <item> or <item attr…>, not <itemx>
        if !after.starts_with('>') && !after.starts_with(' ') && !after.starts_with('\n') {
            rest = after;
            continue;
        }
        match after.find(&close) {
            Some(j) => {
                out.push(after[..j].to_string());
                rest = &after[j + close.len()..];
            }
            None => break,
        }
    }
    out
}

fn tag_text(b: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let mut rest = b;
    loop {
        let i = rest.find(&open)?;
        let after = &rest[i + open.len()..];
        if after.starts_with('>') || after.starts_with(' ') {
            let gt = after.find('>')?;
            if after[..gt].ends_with('/') {
                rest = &after[gt + 1..];
                continue;
            }
            let body = &after[gt + 1..];
            let end = body.find(&format!("</{tag}>"))?;
            let mut t = body[..end].trim().to_string();
            if let Some(x) = t.strip_prefix("<![CDATA[") {
                t = x.trim_end_matches("]]>").to_string();
            }
            return Some(unescape(&t));
        }
        rest = after;
    }
}

fn attr(b: &str, tag: &str, name: &str) -> Option<String> {
    let i = b.find(&format!("<{tag} "))?;
    let gt = b[i..].find('>')? + i;
    let inside = &b[i..gt];
    let k = inside.find(&format!("{name}=\""))? + name.len() + 2;
    let end = inside[k..].find('"')? + k;
    Some(unescape(&inside[k..end]))
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

fn clean(s: &str, limit: usize) -> String {
    // Steam's [b]…[/b] tags and HTML
    let mut out = String::new();
    let mut skip: Option<char> = None;
    for c in s.chars() {
        match (skip, c) {
            (None, '<') => skip = Some('>'),
            (None, '[') => skip = Some(']'),
            (Some(e), x) if x == e => {
                skip = None;
                out.push(' ');
            }
            (Some(_), _) => {}
            (None, x) => out.push(x),
        }
    }
    let out = unescape(&out.split_whitespace().collect::<Vec<_>>().join(" "));
    if out.chars().count() <= limit {
        out
    } else {
        let cut: String = out.chars().take(limit).collect();
        format!("{}…", cut.rsplit_once(' ').map(|(a, _)| a).unwrap_or(&cut))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_rss_and_atom() {
        let rss = r#"<rss><channel><title>x</title>
          <item><title><![CDATA[Big & new]]></title><link>https://a/1</link><guid>1</guid><description>&lt;p&gt;Hello&lt;/p&gt;</description></item>
          <item><title>Older</title><link>https://a/2</link></item></channel></rss>"#;
        let v = super::feed(rss).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].title, "Big & new");
        assert_eq!(v[0].text, "Hello");
        assert!(v[0].ts > v[1].ts);
        let atom = r#"<feed><entry><title>A</title><link href="https://b/1"/><id>x1</id><summary>S</summary></entry></feed>"#;
        let v = super::feed(atom).unwrap();
        assert_eq!(v[0].link, "https://b/1");
        assert_eq!(v[0].id, "x1");
    }
}

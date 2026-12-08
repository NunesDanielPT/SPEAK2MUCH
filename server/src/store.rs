//! What the server keeps on disk besides rooms: groups, members, bans, the
//! privilege key, chat history and forums. Small JSON files in the data folder,
//! written atomically (temp file + rename).

use s2m_proto::*;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    match std::fs::read_to_string(path) {
        Ok(t) => serde_json::from_str(&t).unwrap_or_else(|e| {
            tracing::warn!("{} is damaged ({e}); starting empty", path.display());
            T::default()
        }),
        Err(_) => T::default(),
    }
}

pub fn save<T: Serialize>(path: &Path, value: &T) {
    let tmp = path.with_extension("tmp");
    let res = serde_json::to_vec_pretty(value)
        .map_err(std::io::Error::other)
        .and_then(|b| std::fs::write(&tmp, b))
        .and_then(|_| std::fs::rename(&tmp, path));
    if let Err(e) = res {
        tracing::warn!("could not save {}: {e}", path.display());
    }
}

// ---------------------------------------------------------------- groups

pub fn default_groups() -> Vec<GroupInfo> {
    let g = |id, name: &str, power, perms| GroupInfo {
        id,
        name: name.into(),
        power,
        perms,
        icon: None,
        color: None,
        builtin: true,
    };
    vec![
        g(GROUP_SUPERADMIN, "SUPERADMIN", 100, PERM_ALL),
        g(
            GROUP_ADMIN,
            "ADMIN",
            80,
            PERM_TEMP_ROOMS
                | PERM_ROOMS
                | PERM_MOVE_KICK
                | PERM_BAN
                | PERM_ANNOUNCE
                | PERM_SERVER
                | PERM_ASSIGN_GROUPS
                | PERM_PLAYER_DETAILS
                | PERM_MODERATE_POSTS,
        ),
        g(GROUP_MOD, "MOD", 60, PERM_TEMP_ROOMS | PERM_ROOMS | PERM_MOVE_KICK | PERM_BAN | PERM_MODERATE_POSTS),
        g(GROUP_SUPERUSER, "SUPER-USER", 40, PERM_TEMP_ROOMS),
        g(GROUP_USER, "USER", 10, 0),
    ]
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Member {
    pub nickname: String,
    pub groups: Vec<u32>,
    pub first_seen: u64,
    pub last_seen: u64,
    #[serde(default)]
    pub last_ip: String,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Perms {
    pub groups: Vec<GroupInfo>,
    /// identity -> member
    pub members: BTreeMap<String, Member>,
    pub bans: Vec<BanInfo>,
    pub next_ban: u32,
    /// one-time key that makes its user SUPERADMIN (until someone uses it)
    pub privilege_key: Option<String>,
}

impl Perms {
    pub fn group(&self, id: u32) -> Option<&GroupInfo> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// Groups of an identity (USER when it has none).
    pub fn groups_of(&self, identity: &str) -> Vec<u32> {
        let g: Vec<u32> = self
            .members
            .get(identity)
            .map(|m| m.groups.iter().copied().filter(|id| self.group(*id).is_some()).collect())
            .unwrap_or_default();
        if g.is_empty() {
            vec![GROUP_USER]
        } else {
            g
        }
    }

    pub fn power_of(&self, groups: &[u32]) -> u8 {
        groups.iter().filter_map(|g| self.group(*g)).map(|g| g.power).max().unwrap_or(0)
    }

    pub fn perms_of(&self, groups: &[u32]) -> u32 {
        groups.iter().filter_map(|g| self.group(*g)).fold(0, |a, g| a | g.perms)
    }

    pub fn has_superadmin(&self) -> bool {
        self.members.values().any(|m| m.groups.contains(&GROUP_SUPERADMIN))
    }

    /// The active ban for this identity or IP, if any (expired bans are dropped).
    pub fn ban_for(&mut self, identity: &str, ip: &str) -> Option<BanInfo> {
        let t = now();
        self.bans.retain(|b| b.until.map(|u| u > t).unwrap_or(true));
        self.bans
            .iter()
            .find(|b| (!b.identity.is_empty() && b.identity == identity) || (!b.ip.is_empty() && b.ip == ip))
            .cloned()
    }

    pub fn member_list(&self, online: &[String]) -> Vec<MemberInfo> {
        let mut v: Vec<MemberInfo> = self
            .members
            .iter()
            .map(|(id, m)| MemberInfo {
                identity: id.clone(),
                nickname: m.nickname.clone(),
                groups: self.groups_of(id),
                first_seen: m.first_seen,
                last_seen: m.last_seen,
                online: online.iter().any(|o| o == id),
            })
            .collect();
        v.sort_by(|a, b| b.online.cmp(&a.online).then(b.last_seen.cmp(&a.last_seen)));
        v.truncate(500);
        v
    }
}

pub fn new_privilege_key() -> String {
    use rand::Rng;
    const A: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut r = rand::thread_rng();
    let part = |r: &mut rand::rngs::ThreadRng| (0..5).map(|_| A[r.gen_range(0..A.len())] as char).collect::<String>();
    format!("{}-{}-{}-{}", part(&mut r), part(&mut r), part(&mut r), part(&mut r))
}

// ---------------------------------------------------------------- chat history

pub const HISTORY: usize = 500;

fn scope_key(s: ChatScope) -> Option<String> {
    match s {
        ChatScope::Server => Some("server".into()),
        ChatScope::Channel(c) => Some(format!("room-{c}")),
        ChatScope::Private(_) => None,
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct Forum {
    pub posts: Vec<ForumPost>,
    /// post id -> replies
    pub replies: HashMap<u64, Vec<ChatMessage>>,
}

pub struct Community {
    dir: PathBuf,
    pub next_id: u64,
    history: HashMap<String, VecDeque<ChatMessage>>,
    forums: HashMap<u32, Forum>,
}

impl Community {
    pub fn new(data: &Path) -> Self {
        let dir = data.join("community");
        let _ = std::fs::create_dir_all(&dir);
        let mut c = Self { dir, next_id: now() * 1000, history: HashMap::new(), forums: HashMap::new() };
        // ids keep growing across restarts
        if let Ok(rd) = std::fs::read_dir(&c.dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if let Some(key) = name.strip_suffix(".chat.json") {
                    let v: VecDeque<ChatMessage> = load(&e.path());
                    if let Some(m) = v.back() {
                        c.next_id = c.next_id.max(m.id + 1);
                    }
                    c.history.insert(key.to_string(), v);
                } else if let Some(id) = name.strip_prefix("forum-").and_then(|n| n.strip_suffix(".json")) {
                    if let Ok(id) = id.parse::<u32>() {
                        let f: Forum = load(&e.path());
                        for p in &f.posts {
                            c.next_id = c.next_id.max(p.id + 1);
                        }
                        for r in f.replies.values().flatten() {
                            c.next_id = c.next_id.max(r.id + 1);
                        }
                        c.forums.insert(id, f);
                    }
                }
            }
        }
        c
    }

    pub fn alloc(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn save_history(&self, key: &str) {
        if let Some(v) = self.history.get(key) {
            save(&self.dir.join(format!("{key}.chat.json")), v);
        }
    }

    pub fn history(&self, s: ChatScope) -> Vec<ChatMessage> {
        scope_key(s)
            .and_then(|k| self.history.get(&k))
            .map(|v| v.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn push(&mut self, s: ChatScope, m: ChatMessage) {
        let Some(k) = scope_key(s) else { return };
        let v = self.history.entry(k.clone()).or_default();
        v.push_back(m);
        while v.len() > HISTORY {
            v.pop_front();
        }
        self.save_history(&k);
    }

    pub fn get_mut(&mut self, s: ChatScope, id: u64) -> Option<&mut ChatMessage> {
        let k = scope_key(s)?;
        self.history.get_mut(&k)?.iter_mut().find(|m| m.id == id)
    }

    pub fn touch(&self, s: ChatScope) {
        if let Some(k) = scope_key(s) {
            self.save_history(&k);
        }
    }

    pub fn delete(&mut self, s: ChatScope, id: u64) -> bool {
        let Some(k) = scope_key(s) else { return false };
        let Some(v) = self.history.get_mut(&k) else { return false };
        let n = v.len();
        v.retain(|m| m.id != id);
        let changed = v.len() != n;
        if changed {
            self.save_history(&k);
        }
        changed
    }

    pub fn drop_room(&mut self, channel: u32) {
        self.history.remove(&format!("room-{channel}"));
        let _ = std::fs::remove_file(self.dir.join(format!("room-{channel}.chat.json")));
        self.forums.remove(&channel);
        let _ = std::fs::remove_file(self.dir.join(format!("forum-{channel}.json")));
    }

    // ---- forums
    pub fn forum(&mut self, channel: u32) -> &mut Forum {
        self.forums.entry(channel).or_default()
    }

    pub fn save_forum(&self, channel: u32) {
        if let Some(f) = self.forums.get(&channel) {
            save(&self.dir.join(format!("forum-{channel}.json")), f);
        }
    }

    pub fn forum_list(&self, channel: u32) -> Vec<ForumPost> {
        let mut v = self.forums.get(&channel).map(|f| f.posts.clone()).unwrap_or_default();
        v.sort_by(|a, b| b.last_activity.cmp(&a.last_activity));
        v
    }
}

/// First http(s) link in a text.
pub fn first_link(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(|w| w.trim_end_matches(|c: char| matches!(c, ')' | ']' | '>' | ',' | '.' | '!' | '?' | '"' | '\'')).to_string())
        .filter(|u| u.len() <= 500)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links() {
        assert_eq!(first_link("look https://example.com/a, ok").as_deref(), Some("https://example.com/a"));
        assert_eq!(first_link("no link here"), None);
    }
    #[test]
    fn groups_power() {
        let p = Perms { groups: default_groups(), ..Default::default() };
        assert_eq!(p.groups_of("nobody"), vec![GROUP_USER]);
        assert!(p.power_of(&[GROUP_ADMIN]) > p.power_of(&[GROUP_MOD]));
        assert_eq!(p.perms_of(&[GROUP_SUPERADMIN]), PERM_ALL);
        assert_eq!(p.perms_of(&[GROUP_ADMIN]) & PERM_GROUPS, 0);
    }
    #[test]
    fn key_format() {
        let k = new_privilege_key();
        assert_eq!(k.len(), 23);
    }
}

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
            // keep the file aside: starting empty must never overwrite what was there
            let keep = path.with_extension(format!("damaged-{}.json", now()));
            let _ = std::fs::copy(path, &keep);
            tracing::warn!(
                "{} could not be read ({e}); starting empty, the old file was kept as {}",
                path.display(),
                keep.display()
            );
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
                | PERM_REORDER_ROOMS
                | PERM_FILE_ROOMS
                | PERM_FILES_ANYWHERE
                | PERM_MOVE
                | PERM_KICK
                | PERM_BAN
                | PERM_ANNOUNCE
                | PERM_SERVER
                | PERM_ASSIGN_GROUPS
                | PERM_PLAYER_DETAILS
                | PERM_MODERATE_POSTS
                | PERM_SERVER_CHAT
                | PERM_CLEAR_CHAT
                | PERM_SEE_JOINS
                | PERM_INVITE
                | PERM_AUDIT
                | PERM_BOTS,
        ),
        g(
            GROUP_MOD,
            "MOD",
            60,
            PERM_TEMP_ROOMS
                | PERM_ROOMS
                | PERM_REORDER_ROOMS
                | PERM_MOVE
                | PERM_KICK
                | PERM_BAN
                | PERM_MODERATE_POSTS
                | PERM_SERVER_CHAT
                | PERM_SEE_JOINS
                | PERM_INVITE,
        ),
        g(GROUP_SUPERUSER, "SUPER-USER", 40, PERM_TEMP_ROOMS),
        g(GROUP_USER, "USER", 10, 0),
        g(GROUP_NEWCOMER, "NEWCOMER", 1, 0),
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
    /// came in with an invite link: may come back without the server password
    #[serde(default)]
    pub invited: bool,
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
    /// identity of the owner (whoever last used a privilege key): above every SUPERADMIN
    #[serde(default)]
    pub owner: Option<String>,
    /// file format version (permissions added later are given to the groups that had the old ones)
    #[serde(default)]
    pub version: u32,
}

pub const PERMS_VERSION: u32 = 5;

impl Perms {
    /// v1 -> v2: "move and remove" became separate MOVE and KICK; dragging rooms and
    /// file rooms came in; groups that could do the old thing get the new ones.
    pub fn migrate(&mut self) {
        if self.version < 2 {
            for g in &mut self.groups {
                if g.perms & PERM_MOVE != 0 {
                    g.perms |= PERM_KICK;
                }
                if g.perms & PERM_ROOMS != 0 {
                    g.perms |= PERM_REORDER_ROOMS;
                    if g.power >= 80 {
                        g.perms |= PERM_FILE_ROOMS | PERM_FILES_ANYWHERE;
                    }
                }
            }
        }
        // v2 -> v3: server chat became write-by-permission; clearing chats and seeing
        // joins/leaves came in. Admins and mods keep writing; admins clear.
        if self.version < 3 {
            for g in &mut self.groups {
                if g.power >= 60 {
                    g.perms |= PERM_SERVER_CHAT | PERM_SEE_JOINS;
                }
                if g.power >= 80 {
                    g.perms |= PERM_CLEAR_CHAT;
                }
            }
        }
        // v3 -> v4: invite links and the audit log came in
        if self.version < 4 {
            for g in &mut self.groups {
                if g.power >= 60 {
                    g.perms |= PERM_INVITE;
                }
                if g.power >= 80 {
                    g.perms |= PERM_AUDIT;
                }
            }
        }
        // v4 -> v5: bots came in
        if self.version < 5 {
            for g in &mut self.groups {
                if g.power >= 80 {
                    g.perms |= PERM_BOTS;
                }
            }
        }
        self.version = PERMS_VERSION;
    }
}

/// Identities used to be the app's secret itself, and everyone could see them.
/// Now they are a fingerprint of a key the app proves it has. Once, every
/// stored secret is swapped for its fingerprint in every data file, so people
/// keep their groups, bans, messages and posts.
pub fn migrate_identities(data_dir: &Path) {
    let marker = data_dir.join("identities-v2");
    if marker.exists() {
        return;
    }
    let perms: Perms = load(&data_dir.join("perms.json"));
    let is_secret = |s: &str| s.len() >= 8 && s.len() <= 128 && !s.contains(['"', '\\']);
    let mut map: Vec<(String, String)> = perms
        .members
        .keys()
        .chain(perms.bans.iter().map(|b| &b.identity))
        .filter(|s| is_secret(s))
        .map(|s| (s.clone(), s2m_proto::secure::identity_of_secret(s)))
        .collect();
    map.sort();
    map.dedup();
    // longest first, so a secret that starts another one can't cut it
    map.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    let mut changed = 0;
    if !map.is_empty() {
        let mut stack = vec![data_dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name().map(|n| n != "backups").unwrap_or(false) {
                        stack.push(p);
                    }
                    continue;
                }
                if p.extension().map(|x| x != "json").unwrap_or(true) {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&p) else {
                    continue;
                };
                let mut out = text.clone();
                for (old, new) in &map {
                    // only whole JSON strings: "secret"
                    out = out.replace(&format!("\"{old}\""), &format!("\"{new}\""));
                }
                if out != text {
                    let tmp = p.with_extension("tmp");
                    if std::fs::write(&tmp, &out)
                        .and_then(|_| std::fs::rename(&tmp, &p))
                        .is_ok()
                    {
                        changed += 1;
                    }
                }
            }
        }
        tracing::info!(
            "identities: {} people moved to proven keys ({changed} files)",
            map.len()
        );
    }
    let _ = std::fs::write(&marker, b"identities are key fingerprints\n");
}

/// Audit log and invite links (admin.json).
#[derive(Serialize, Deserialize, Default)]
pub struct AdminLog {
    /// newest at the back
    pub audit: VecDeque<AuditEntry>,
    pub invites: Vec<InviteInfo>,
    #[serde(default)]
    pub bots: Vec<BotAccount>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct BotAccount {
    pub id: u32,
    pub name: String,
    /// digest of the token (the token itself is shown once and never kept)
    pub token_hash: String,
    pub created: u64,
    pub by: String,
}

impl BotAccount {
    pub fn identity(&self) -> String {
        format!("bot-{}", self.id)
    }
}

/// `s2mbot_` and 40 random letters and digits.
pub fn new_bot_token() -> String {
    use rand::Rng;
    const A: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut r = rand::thread_rng();
    let s: String = (0..40)
        .map(|_| A[r.gen_range(0..A.len())] as char)
        .collect();
    format!("s2mbot_{s}")
}

pub const AUDIT_KEEP: usize = 2000;

/// 10 letters and digits, easy to read (no 0/O, 1/l/I).
pub fn new_invite_code() -> String {
    use rand::Rng;
    const A: &[u8] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut r = rand::thread_rng();
    (0..10)
        .map(|_| A[r.gen_range(0..A.len())] as char)
        .collect()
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
            .map(|m| {
                m.groups
                    .iter()
                    .copied()
                    .filter(|id| self.group(*id).is_some())
                    .collect()
            })
            .unwrap_or_default();
        if g.is_empty() {
            vec![GROUP_USER]
        } else {
            g
        }
    }

    /// Power of one person: the owner is above everyone (101).
    pub fn power_for(&self, identity: &str, groups: &[u32]) -> u8 {
        if self.owner.as_deref() == Some(identity) {
            return OWNER_POWER;
        }
        self.power_of(groups)
    }
    pub fn power_of(&self, groups: &[u32]) -> u8 {
        groups
            .iter()
            .filter_map(|g| self.group(*g))
            .map(|g| g.power)
            .max()
            .unwrap_or(0)
    }

    pub fn perms_of(&self, groups: &[u32]) -> u32 {
        groups
            .iter()
            .filter_map(|g| self.group(*g))
            .fold(0, |a, g| a | g.perms)
    }

    pub fn has_superadmin(&self) -> bool {
        self.members
            .values()
            .any(|m| m.groups.contains(&GROUP_SUPERADMIN))
    }

    /// The active ban for this identity or IP, if any (expired bans are dropped).
    pub fn ban_for(&mut self, identity: &str, ip: &str) -> Option<BanInfo> {
        self.ban_for_all(identity, ip, "")
    }

    /// A ban that holds this identity, address or network card (whichever it was made with).
    pub fn ban_for_all(&mut self, identity: &str, ip: &str, mac: &str) -> Option<BanInfo> {
        let t = now();
        self.bans.retain(|b| b.until.map(|u| u > t).unwrap_or(true));
        self.bans
            .iter()
            .find(|b| {
                (!b.identity.is_empty() && b.identity == identity)
                    || (!b.ip.is_empty() && b.ip == ip)
                    || (!b.mac.is_empty() && b.mac == mac)
            })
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

/// The owner's level: one above SUPERADMIN.
pub const OWNER_POWER: u8 = 101;

/// Where `speak2much-server privilege-key` leaves a fresh key for the running server.
pub const NEW_KEY_FILE: &str = "new-privilege-key";

pub fn new_privilege_key() -> String {
    use rand::Rng;
    const A: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut r = rand::thread_rng();
    let part = |r: &mut rand::rngs::ThreadRng| {
        (0..5)
            .map(|_| A[r.gen_range(0..A.len())] as char)
            .collect::<String>()
    };
    format!(
        "{}-{}-{}-{}",
        part(&mut r),
        part(&mut r),
        part(&mut r),
        part(&mut r)
    )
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
        let mut c = Self {
            dir,
            next_id: now() * 1000,
            history: HashMap::new(),
            forums: HashMap::new(),
        };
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
                } else if let Some(id) = name
                    .strip_prefix("forum-")
                    .and_then(|n| n.strip_suffix(".json"))
                {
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

    /// Empty a chat (room or server).
    pub fn clear(&mut self, s: ChatScope) {
        let Some(k) = scope_key(s) else { return };
        self.history.remove(&k);
        let _ = std::fs::remove_file(self.dir.join(format!("{k}.chat.json")));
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
        let Some(v) = self.history.get_mut(&k) else {
            return false;
        };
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
        let mut v = self
            .forums
            .get(&channel)
            .map(|f| f.posts.clone())
            .unwrap_or_default();
        v.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.last_activity.cmp(&a.last_activity))
        });
        v
    }
}

/// First http(s) link in a text.
pub fn first_link(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(|w| {
            w.trim_end_matches(|c: char| {
                matches!(c, ')' | ']' | '>' | ',' | '.' | '!' | '?' | '"' | '\'')
            })
            .to_string()
        })
        .filter(|u| u.len() <= 500)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links() {
        assert_eq!(
            first_link("look https://example.com/a, ok").as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(first_link("no link here"), None);
    }
    #[test]
    fn groups_power() {
        let p = Perms {
            groups: default_groups(),
            ..Default::default()
        };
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

// ---------------------------------------------------------------- file rooms

#[derive(Serialize, Deserialize, Default)]
pub struct FileIndex {
    pub files: Vec<FileEntry>,
    pub next: u64,
}

/// Shared folders: `<data>/files/<room>/index.json` plus one `<id>.bin` per file.
pub struct FileStore {
    dir: PathBuf,
    rooms: HashMap<u32, FileIndex>,
}

impl FileStore {
    pub fn new(data: &Path) -> Self {
        let dir = data.join("files");
        let mut rooms = HashMap::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let Some(id) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
                    continue;
                };
                let idx: FileIndex = load(&e.path().join("index.json"));
                // forget entries whose data is gone; drop half-finished uploads
                let idx = FileIndex {
                    files: idx
                        .files
                        .into_iter()
                        .filter(|f| e.path().join(format!("{}.bin", f.id)).exists())
                        .collect(),
                    next: idx.next,
                };
                if let Ok(inner) = std::fs::read_dir(e.path()) {
                    for f in inner.flatten() {
                        if f.file_name().to_string_lossy().starts_with(".up-") {
                            let _ = std::fs::remove_file(f.path());
                        }
                    }
                }
                rooms.insert(id, idx);
            }
        }
        Self { dir, rooms }
    }

    pub fn room_dir(&self, room: u32) -> PathBuf {
        self.dir.join(room.to_string())
    }

    pub fn blob(&self, room: u32, file: u64) -> PathBuf {
        self.room_dir(room).join(format!("{file}.bin"))
    }

    pub fn list(&self, room: u32) -> Vec<FileEntry> {
        let mut v = self
            .rooms
            .get(&room)
            .map(|r| r.files.clone())
            .unwrap_or_default();
        v.sort_by(|a, b| b.ts.cmp(&a.ts).then(b.id.cmp(&a.id)));
        v
    }

    pub fn used(&self) -> u64 {
        self.rooms
            .values()
            .flat_map(|r| r.files.iter())
            .map(|f| f.size)
            .sum()
    }

    pub fn get(&self, room: u32, file: u64) -> Option<&FileEntry> {
        self.rooms.get(&room)?.files.iter().find(|f| f.id == file)
    }

    pub fn get_mut(&mut self, room: u32, file: u64) -> Option<&mut FileEntry> {
        self.rooms
            .get_mut(&room)?
            .files
            .iter_mut()
            .find(|f| f.id == file)
    }

    /// Moves a finished upload into place and lists it.
    pub fn add(
        &mut self,
        room: u32,
        tmp: &Path,
        mut entry: FileEntry,
    ) -> std::io::Result<FileEntry> {
        let idx = self.rooms.entry(room).or_default();
        idx.next += 1;
        entry.id = idx.next;
        std::fs::rename(
            tmp,
            self.dir
                .join(room.to_string())
                .join(format!("{}.bin", entry.id)),
        )?;
        idx.files.push(entry.clone());
        self.save(room);
        Ok(entry)
    }

    pub fn remove(&mut self, room: u32, file: u64) -> bool {
        let Some(idx) = self.rooms.get_mut(&room) else {
            return false;
        };
        let before = idx.files.len();
        idx.files.retain(|f| f.id != file);
        if idx.files.len() == before {
            return false;
        }
        let _ = std::fs::remove_file(self.blob(room, file));
        self.save(room);
        true
    }

    pub fn drop_room(&mut self, room: u32) {
        self.rooms.remove(&room);
        let _ = std::fs::remove_dir_all(self.room_dir(room));
    }

    pub fn save(&self, room: u32) {
        if let Some(idx) = self.rooms.get(&room) {
            let _ = std::fs::create_dir_all(self.room_dir(room));
            save(&self.room_dir(room).join("index.json"), idx);
        }
    }
}

/// A file name that is safe to show and to save on any OS.
pub fn clean_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let s: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        .take(120)
        .collect();
    let s = s.trim().trim_start_matches('.').trim().to_string();
    if s.is_empty() {
        "file".into()
    } else {
        s
    }
}

#[cfg(test)]
mod file_tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(clean_file_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_file_name("C:\\x\\my clip?.mp4"), "my clip.mp4");
        assert_eq!(clean_file_name("..."), "file");
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    #[test]
    fn old_secrets_become_fingerprints_once() {
        let dir = std::env::temp_dir().join("s2m-idmig");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("history")).unwrap();
        let secret = "0123456789abcdef0123456789abcdef01234567";
        let mut p = Perms::default();
        p.members.insert(
            secret.into(),
            Member {
                nickname: "Ana".into(),
                groups: vec![GROUP_SUPERADMIN],
                ..Default::default()
            },
        );
        save(&dir.join("perms.json"), &p);
        std::fs::write(
            dir.join("history/1.json"),
            format!("[{{\"from_identity\":\"{secret}\",\"text\":\"hi {secret}x\"}}]"),
        )
        .unwrap();
        migrate_identities(&dir);
        let new = s2m_proto::secure::identity_of_secret(secret);
        let p: Perms = load(&dir.join("perms.json"));
        assert!(p.members.contains_key(&new) && !p.members.contains_key(secret));
        let h = std::fs::read_to_string(dir.join("history/1.json")).unwrap();
        assert!(h.contains(&format!("\"{new}\"")));
        // text that merely contains it is left alone
        assert!(h.contains(&format!("hi {secret}x")));
        // a second run changes nothing
        migrate_identities(&dir);
        let p2: Perms = load(&dir.join("perms.json"));
        assert!(p2.members.contains_key(&new));
    }
}

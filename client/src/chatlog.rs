//! Private chats and friend chats, kept on this computer only (in the profile's
//! folder, never on a server), so they are still there after the app restarts.

use s2m_proto::ChatMessage;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// lines kept per conversation
const KEEP: usize = 300;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedDm {
    pub mine: bool,
    pub text: String,
    #[serde(default)]
    pub poke: bool,
    pub ts: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedMsg {
    pub mine: bool,
    pub msg: ChatMessage,
}

#[derive(Serialize, Deserialize, Default)]
pub struct ChatLog {
    /// friend code -> conversation
    #[serde(default)]
    pub friends: HashMap<String, Vec<SavedDm>>,
    /// "server|identity" -> private chat with that person on that server
    #[serde(default)]
    pub private: HashMap<String, Vec<SavedMsg>>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl ChatLog {
    pub fn load() -> Self {
        Self::load_from(crate::config::profile_dir().join("chats.json"))
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut l: ChatLog = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        l.path = Some(path);
        l
    }

    fn save(&self) {
        let Some(p) = &self.path else { return };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(j) = serde_json::to_string(self) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, j).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }

    pub fn key(server: &str, identity: &str) -> String {
        format!("{server}|{identity}")
    }

    pub fn add_friend(&mut self, code: &str, line: SavedDm) {
        let v = self.friends.entry(code.to_string()).or_default();
        v.push(line);
        trim(v);
        self.save();
    }

    pub fn add_private(&mut self, server: &str, identity: &str, m: SavedMsg) {
        if identity.is_empty() {
            return;
        }
        let v = self.private.entry(Self::key(server, identity)).or_default();
        if v.iter().any(|x| x.msg.id == m.msg.id && m.msg.id != 0) {
            return;
        }
        v.push(m);
        trim(v);
        self.save();
    }

    pub fn private_with(&self, server: &str, identity: &str) -> &[SavedMsg] {
        self.private
            .get(&Self::key(server, identity))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }
}

fn trim<T>(v: &mut Vec<T>) {
    if v.len() > KEEP {
        let extra = v.len() - KEEP;
        v.drain(..extra);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_chats_between_runs() {
        let dir = std::env::temp_dir().join(format!("s2m-chatlog-{}", std::process::id()));
        let path = dir.join("chats.json");
        let mut l = ChatLog::load_from(path.clone());
        l.add_friend(
            "ABC",
            SavedDm {
                mine: true,
                text: "hi".into(),
                poke: false,
                ts: 1,
            },
        );
        let msg = ChatMessage {
            id: 7,
            text: "hello".into(),
            ..Default::default()
        };
        l.add_private(
            "host:9987",
            "id1",
            SavedMsg {
                mine: false,
                msg: msg.clone(),
            },
        );
        // the same message twice is kept once
        l.add_private("host:9987", "id1", SavedMsg { mine: false, msg });
        let again = ChatLog::load_from(path);
        assert_eq!(again.friends["ABC"][0].text, "hi");
        assert_eq!(again.private_with("host:9987", "id1").len(), 1);
        assert_eq!(again.private_with("host:9987", "id1")[0].msg.text, "hello");
        for i in 0..400 {
            let mut l = ChatLog::load_from(dir.join("trim.json"));
            l.add_friend(
                "X",
                SavedDm {
                    mine: false,
                    text: i.to_string(),
                    poke: false,
                    ts: i,
                },
            );
        }
        let t = ChatLog::load_from(dir.join("trim.json"));
        assert_eq!(t.friends["X"].len(), KEEP);
        assert_eq!(t.friends["X"].last().unwrap().text, "399");
        let _ = std::fs::remove_dir_all(dir);
    }
}

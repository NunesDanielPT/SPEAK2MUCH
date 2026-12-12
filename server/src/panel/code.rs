//! Code bots: a Python program the panel runs, with its own libraries.
//!
//! Each one lives in `<data>/bots/<id>/`:
//!   main.py        the code typed in the panel (or `repo/` cloned from GitHub)
//!   s2m.py         the helper that talks to the server (always the panel's copy)
//!   venv/          its Python, with websockets + its libraries (pip)
//!   data/          a folder it may keep things in (BOT_DATA_DIR)
//! The panel starts it with S2M_BOT_URL and S2M_BOT_TOKEN, shows what it prints in the
//! bot's log and starts it again if it stops.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

use super::bots::SharedLog;

pub const HELPER: &str = include_str!("../../../examples/bots/s2m.py");

pub fn example(pt: bool) -> String {
    let (title, hello, joined) = if pt {
        ("O meu bot", "Diz olá", "Bem-vindo, {name}! 👋")
    } else {
        ("My bot", "Says hello", "Welcome, {name}! 👋")
    };
    format!(
        r#""""A SPEAK2MUCH bot in Python.

s2m.py (next to this file) talks to the server: rooms, people, chat, sound.
Libraries: write them in "Libraries", one per line (like requirements.txt).
Whatever you print() shows up in the bot's log.
"""
import asyncio

from s2m import Bot, L

bot = Bot()
bot.title = "{title}"
bot.add_standard_commands()  # !help, !control, !status, !avatar


@bot.command("!hello", help="{hello}", public=True)
async def hello(bot, scope, msg, args):
    name = bot.people.get(msg["from"], {{}}).get("nickname", "?")
    await bot.say(scope, f"Hello, {{name}}! 👋")


@bot.on("ClientJoined")
async def joined(bot, person):
    if not person.get("bot"):
        name = person["nickname"]
        await bot.say({{"Private": person["id"]}}, f"{joined}")


if __name__ == "__main__":
    print("started")
    asyncio.run(bot.run())
"#
    )
}

pub struct CodeEnv {
    pub dir: PathBuf,
    pub port: u16,
    pub token: String,
    pub lang: String,
    pub code: String,
    pub requirements: String,
    pub repo: String,
    pub entry: String,
    /// BOT_CONTROL for s2m.py: who may use its commands ("" = everyone)
    pub control: String,
    pub log: SharedLog,
}

impl CodeEnv {
    fn say(&self, s: impl Into<String>) {
        self.log.lock().unwrap().push(s.into());
    }
    fn work_dir(&self) -> PathBuf {
        if self.repo.trim().is_empty() {
            self.dir.clone()
        } else {
            self.dir.join("repo")
        }
    }
}

/// A GitHub (or other git) address we are willing to clone.
pub fn valid_repo(r: &str) -> bool {
    let r = r.trim();
    r.is_empty()
        || (r.starts_with("https://")
            && !r.contains(char::is_whitespace)
            && !r.starts_with("https://-")
            && r.len() < 300)
}

/// Runs a command, putting what it prints in the log; true if it worked.
async fn run_logged(env: &CodeEnv, cmd: &mut Command, what: &str, quiet: bool) -> bool {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            env.say(format!("✖ {what}: {e}"));
            return false;
        }
    };
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let pump = |r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, show: bool| {
        let log = env.log.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(r).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                if show && !l.trim().is_empty() {
                    log.lock().unwrap().push(format!("  {}", clip(&l)));
                }
            }
        })
    };
    let a = pump(Box::new(out), !quiet);
    let b = pump(Box::new(err), true);
    let ok = matches!(
        tokio::time::timeout(Duration::from_secs(900), child.wait()).await,
        Ok(Ok(s)) if s.success()
    );
    let _ = a.await;
    let _ = b.await;
    if !ok {
        env.say(format!("✖ {what} failed"));
    }
    ok
}

fn clip(l: &str) -> String {
    l.chars().take(400).collect()
}

fn hash(s: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    format!("{:x}", h.finish())
}

fn python() -> &'static str {
    if Path::new("/usr/bin/python3").exists() || which("python3") {
        "python3"
    } else {
        "python"
    }
}

fn which(cmd: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file()))
        .unwrap_or(false)
}

fn venv_python(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        dir.join("venv").join("Scripts").join("python.exe")
    } else {
        dir.join("venv").join("bin").join("python")
    }
}

/// Files, clone, venv and libraries. False if the bot can't start.
async fn prepare(env: &CodeEnv) -> bool {
    let _ = std::fs::create_dir_all(env.dir.join("data"));
    let _ = std::fs::write(env.dir.join("s2m.py"), HELPER);
    if env.repo.trim().is_empty() {
        let _ = std::fs::write(env.dir.join("main.py"), &env.code);
    } else if !env.dir.join("repo").join(".git").exists() {
        if !which("git") {
            env.say("✖ git isn't installed (the Docker image has it)");
            return false;
        }
        let _ = std::fs::remove_dir_all(env.dir.join("repo"));
        env.say(format!("⬇ getting {}", env.repo.trim()));
        let ok = run_logged(
            env,
            Command::new("git")
                .args(["clone", "--depth", "1", "--", env.repo.trim()])
                .arg(env.dir.join("repo"))
                .env("GIT_TERMINAL_PROMPT", "0"),
            "git clone",
            true,
        )
        .await;
        if !ok {
            return false;
        }
    }
    let py = venv_python(&env.dir);
    if !py.exists() {
        env.say("⚙ making its Python (venv)…");
        if !run_logged(
            env,
            Command::new(python()).args(["-m", "venv"]).arg(env.dir.join("venv")),
            "python -m venv",
            false,
        )
        .await
        {
            env.say("✖ Python with venv is needed (the Docker image has it)");
            return false;
        }
    }
    // libraries: websockets for s2m.py, the ones typed in the panel, the repo's
    let mut req = String::from("websockets>=12\n");
    req.push_str(&env.requirements);
    req.push('\n');
    if let Ok(r) = std::fs::read_to_string(env.work_dir().join("requirements.txt")) {
        req.push_str(&r);
    }
    let h = hash(&req);
    let mark = env.dir.join("venv").join(".s2m-req");
    if std::fs::read_to_string(&mark).ok().as_deref() != Some(h.as_str()) {
        let file = env.dir.join("requirements.panel.txt");
        let _ = std::fs::write(&file, &req);
        env.say("⚙ installing libraries (pip)…");
        let ok = run_logged(
            env,
            Command::new(&py)
                .args(["-m", "pip", "install", "-q", "--disable-pip-version-check", "-r"])
                .arg(&file),
            "pip install",
            false,
        )
        .await;
        if !ok {
            return false;
        }
        let _ = std::fs::write(&mark, h);
        env.say("✔ libraries ready");
    }
    true
}

pub async fn run(env: CodeEnv, mut stop: mpsc::Receiver<()>, alive: Arc<AtomicBool>) {
    let ready = tokio::select! {
        r = prepare(&env) => r,
        _ = stop.recv() => { env.say("■ stopped"); return; }
    };
    if !ready {
        env.say("✖ can't start: fix the above and press Save & restart");
        let _ = stop.recv().await;
        return;
    }
    let entry = if env.entry.trim().is_empty() {
        "main.py".to_string()
    } else {
        env.entry.trim().to_string()
    };
    let work = env.work_dir();
    if !work.join(&entry).is_file() || entry.contains("..") {
        env.say(format!("✖ there's no {entry} to run"));
        let _ = stop.recv().await;
        return;
    }
    let mut wait = 3u64;
    loop {
        let mut cmd = Command::new(venv_python(&env.dir));
        cmd.arg("-u")
            .arg(&entry)
            .current_dir(&work)
            .env("S2M_BOT_URL", format!("ws://127.0.0.1:{}", env.port))
            .env("S2M_BOT_TOKEN", &env.token)
            .env("BOT_DATA_DIR", env.dir.join("data"))
            .env("BOT_LANG", &env.lang)
            .env("BOT_CONTROL", &env.control)
            .env("PYTHONPATH", &env.dir)
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                env.say(format!("✖ can't start Python: {e}"));
                let _ = stop.recv().await;
                return;
            }
        };
        env.say(format!("▶ running {entry}"));
        alive.store(true, Ordering::SeqCst);
        for (r, err) in [
            (Box::new(child.stdout.take().unwrap()) as Box<dyn tokio::io::AsyncRead + Unpin + Send>, false),
            (Box::new(child.stderr.take().unwrap()), true),
        ] {
            let log = env.log.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(r).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    let l = clip(&l);
                    log.lock()
                        .unwrap()
                        .push(if err { format!("! {l}") } else { l });
                }
            });
        }
        let started = Instant::now();
        let status = tokio::select! {
            s = child.wait() => s,
            _ = stop.recv() => {
                let _ = child.kill().await;
                alive.store(false, Ordering::SeqCst);
                env.say("■ stopped");
                return;
            }
        };
        alive.store(false, Ordering::SeqCst);
        if started.elapsed() > Duration::from_secs(60) {
            wait = 3;
        }
        let code = status
            .ok()
            .and_then(|s| s.code())
            .map(|c| c.to_string())
            .unwrap_or_else(|| "?".into());
        env.say(format!("✖ it stopped (code {code}); starting again in {wait} s"));
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(wait)) => {}
            _ = stop.recv() => { env.say("■ stopped"); return; }
        }
        wait = (wait * 2).min(60);
    }
}

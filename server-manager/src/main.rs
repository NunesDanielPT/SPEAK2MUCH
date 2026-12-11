//! SPEAK2MUCH Server for Windows: a small window that runs one or more SPEAK2MUCH
//! servers on this PC. Each server is `speak2much-server.exe` (next to this program)
//! started with its own settings and data folder; the window shows its log, starts
//! and stops it, makes privilege keys and explains which ports to open.

#![cfg_attr(windows, windows_subsystem = "windows")]

use eframe::egui::{self, Align, Color32, Layout, RichText, Rounding, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

const LOG_LINES: usize = 4000;

// ------------------------------------------------------------------ language

static PT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn set_pt(on: bool) {
    PT.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// English, or Portuguese when chosen in the window.
fn t<'a>(en: &'a str, pt: &'a str) -> &'a str {
    if PT.load(std::sync::atomic::Ordering::Relaxed) {
        pt
    } else {
        en
    }
}

// ------------------------------------------------------------------ settings

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct ServerCfg {
    id: u64,
    name: String,
    port: u16,
    /// bot API port; 0 = off
    bot_port: u16,
    admin_password: String,
    server_password: String,
    max_clients: u32,
    data_dir: PathBuf,
    /// start it when this window opens
    auto_start: bool,
    /// more settings, one KEY=value per line (see the README)
    extra: String,
}

impl Default for ServerCfg {
    fn default() -> Self {
        Self {
            id: 0,
            name: "SPEAK2MUCH Server".into(),
            port: 9987,
            bot_port: 0,
            admin_password: String::new(),
            server_password: String::new(),
            max_clients: 64,
            data_dir: PathBuf::new(),
            auto_start: false,
            extra: String::new(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    servers: Vec<ServerCfg>,
    portuguese: bool,
}

fn home_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(p) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(p).join("SPEAK2MUCH Server");
        }
    }
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".speak2much-server"))
        .unwrap_or_else(|| PathBuf::from("speak2much-server-data"))
}

fn store_file() -> PathBuf {
    home_dir().join("servers.json")
}

fn load_store() -> Store {
    std::fs::read_to_string(store_file())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_store(s: &Store) {
    let _ = std::fs::create_dir_all(home_dir());
    if let Ok(j) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(store_file(), j);
    }
}

fn server_exe() -> PathBuf {
    if let Some(p) = std::env::var_os("S2M_SERVER_EXE") {
        return PathBuf::from(p);
    }
    let name = if cfg!(windows) {
        "speak2much-server.exe"
    } else {
        "speak2much-server"
    };
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn random_password() -> String {
    use rand::Rng;
    const A: &[u8] = b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let mut r = rand::thread_rng();
    (0..12)
        .map(|_| A[r.gen_range(0..A.len())] as char)
        .collect()
}

fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "server".into()
    } else {
        s
    }
}

/// This PC's address on the local network (no packet is sent).
fn local_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}

fn port_free(port: u16) -> bool {
    std::net::TcpListener::bind(("0.0.0.0", port)).is_ok()
        && std::net::UdpSocket::bind(("0.0.0.0", port)).is_ok()
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            if it.peek() == Some(&'[') {
                it.next();
                for d in it.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

fn open_folder(p: &Path) {
    let _ = std::fs::create_dir_all(p);
    #[cfg(windows)]
    let _ = Command::new("explorer").arg(p).spawn();
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(p).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = Command::new("xdg-open").arg(p).spawn();
}

/// One Windows Firewall rule for the server program: every port of every server.
/// Asks for administrator rights.
fn firewall_rule() -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe = server_exe();
        let args = format!(
            "advfirewall firewall add rule name=\"SPEAK2MUCH Server\" dir=in action=allow program=\"{}\" enable=yes profile=any",
            exe.display()
        );
        let ps = format!(
            "Start-Process netsh -Verb RunAs -WindowStyle Hidden -Wait -ArgumentList '{}'",
            args.replace('\'', "''")
        );
        let st = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .creation_flags(NO_WINDOW)
            .status()
            .map_err(|e| e.to_string())?;
        if st.success() {
            Ok(())
        } else {
            Err(t(
                "Windows said no (or the question was cancelled).",
                "O Windows recusou (ou a pergunta foi cancelada).",
            )
            .into())
        }
    }
    #[cfg(not(windows))]
    Err(t("Only on Windows.", "Só no Windows.").into())
}

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

fn starts_with_windows() -> bool {
    #[cfg(windows)]
    {
        Command::new("reg")
            .args(["query", RUN_KEY, "/v", "SPEAK2MUCH Server"])
            .creation_flags(NO_WINDOW)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    false
}

fn set_start_with_windows(on: bool) {
    #[cfg(windows)]
    {
        let mut c = Command::new("reg");
        if on {
            let exe = std::env::current_exe().unwrap_or_default();
            c.args([
                "add",
                RUN_KEY,
                "/v",
                "SPEAK2MUCH Server",
                "/t",
                "REG_SZ",
                "/d",
                &format!("\"{}\" --minimized", exe.display()),
                "/f",
            ]);
        } else {
            c.args(["delete", RUN_KEY, "/v", "SPEAK2MUCH Server", "/f"]);
        }
        let _ = c.creation_flags(NO_WINDOW).status();
    }
    let _ = on;
}

// ------------------------------------------------------------------ a running server

struct Running {
    child: Child,
    stdin: Option<ChildStdin>,
    since: Instant,
    /// asked to stop at
    stopping: Option<Instant>,
    /// started with these settings (to tell when a restart is needed)
    cfg: ServerCfg,
}

struct Inst {
    log: VecDeque<String>,
    tx: Sender<String>,
    rx: Receiver<String>,
    run: Option<Running>,
    restart_after_stop: bool,
}

impl Inst {
    fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            log: VecDeque::new(),
            tx,
            rx,
            run: None,
            restart_after_stop: false,
        }
    }
    fn push(&mut self, line: String) {
        if self.log.len() >= LOG_LINES {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }
}

fn env_for(c: &ServerCfg) -> Vec<(String, String)> {
    let mut v = vec![
        ("S2M_DATA".into(), c.data_dir.display().to_string()),
        ("S2M_PORT".into(), c.port.to_string()),
        ("S2M_BOT_PORT".into(), c.bot_port.to_string()),
        ("S2M_NAME".into(), c.name.clone()),
        ("S2M_ADMIN_PASSWORD".into(), c.admin_password.clone()),
        ("S2M_PASSWORD".into(), c.server_password.clone()),
        ("S2M_MAX_CLIENTS".into(), c.max_clients.to_string()),
        ("S2M_STOP_ON_STDIN".into(), "1".into()),
        ("NO_COLOR".into(), "1".into()),
    ];
    for line in c.extra.lines() {
        if let Some((k, val)) = line.split_once('=') {
            let k = k.trim();
            if !k.is_empty() && !k.starts_with('#') {
                v.push((k.to_string(), val.trim().to_string()));
            }
        }
    }
    v
}

fn start(inst: &mut Inst, c: &ServerCfg, ctx: &egui::Context) -> Result<(), String> {
    let exe = server_exe();
    if !exe.exists() {
        return Err(format!(
            "{} {}",
            t("Can't find", "Não encontro"),
            exe.display()
        ));
    }
    if !port_free(c.port) {
        return Err(format!(
            "{} {} {}",
            t("Port", "A porta"),
            c.port,
            t(
                "is already in use (another server or program). Pick another one in Settings.",
                "já está a ser usada (outro servidor ou programa). Escolhe outra em Definições."
            )
        ));
    }
    std::fs::create_dir_all(&c.data_dir).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&exe);
    cmd.envs(env_for(c))
        .current_dir(&c.data_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(NO_WINDOW);
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    for out in [
        child
            .stdout
            .take()
            .map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
        child
            .stderr
            .take()
            .map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let tx = inst.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(strip_ansi(&line)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
    }
    inst.push(format!("── {} ──", t("starting", "a arrancar")));
    inst.run = Some(Running {
        stdin: child.stdin.take(),
        child,
        since: Instant::now(),
        stopping: None,
        cfg: c.clone(),
    });
    Ok(())
}

fn ask_stop(inst: &mut Inst) {
    if let Some(r) = inst.run.as_mut() {
        if r.stopping.is_none() {
            if let Some(i) = r.stdin.as_mut() {
                let _ = writeln!(i, "stop");
                let _ = i.flush();
            }
            r.stdin = None; // closing it also tells the server to stop
            r.stopping = Some(Instant::now());
        }
    }
}

// ------------------------------------------------------------------ the window

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Console,
    Settings,
    Ports,
}

struct App {
    store: Store,
    inst: HashMap<u64, Inst>,
    sel: Option<u64>,
    tab: Tab,
    draft: Option<ServerCfg>,
    note: Option<(String, bool)>,
    key: Option<(String, String)>,
    confirm_close: bool,
    confirm_delete: Option<u64>,
    allow_close: bool,
    autostart_win: bool,
    ip: Option<String>,
    follow: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        let mut store = load_store();
        for (i, s) in store.servers.iter_mut().enumerate() {
            if s.id == 0 {
                s.id = i as u64 + 1;
            }
        }
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(10.0, 5.0);
        cc.egui_ctx.set_style(style);
        let mut app = Self {
            sel: store.servers.first().map(|s| s.id),
            store,
            inst: HashMap::new(),
            tab: Tab::Console,
            draft: None,
            note: None,
            key: None,
            confirm_close: false,
            confirm_delete: None,
            allow_close: false,
            autostart_win: starts_with_windows(),
            ip: local_ip(),
            follow: true,
        };
        set_pt(app.store.portuguese);
        // opened with Windows: start minimised
        if std::env::args().any(|a| a == "--minimized") {
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        // servers marked "start with this window"
        let autos: Vec<ServerCfg> = app
            .store
            .servers
            .iter()
            .filter(|s| s.auto_start)
            .cloned()
            .collect();
        for c in autos {
            let inst = app.inst.entry(c.id).or_insert_with(Inst::new);
            if let Err(e) = start(inst, &c, &cc.egui_ctx) {
                inst.push(format!("✖ {e}"));
            }
        }
        app
    }

    fn new_server(&mut self) {
        let id = self.store.servers.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let n = self.store.servers.len() + 1;
        let name = if n == 1 {
            "SPEAK2MUCH Server".to_string()
        } else {
            format!("SPEAK2MUCH Server {n}")
        };
        // the next free port: 9987, 9997, 10007, ...
        let mut port = 9987u16;
        while self.store.servers.iter().any(|s| {
            [s.port, s.bot_port]
                .iter()
                .any(|p| *p == port || *p == port + 1)
        }) {
            port += 10;
        }
        let mut dir = home_dir().join(slug(&name));
        let mut k = 2;
        while self.store.servers.iter().any(|s| s.data_dir == dir) {
            dir = home_dir().join(format!("{}-{k}", slug(&name)));
            k += 1;
        }
        self.store.servers.push(ServerCfg {
            id,
            name,
            port,
            bot_port: port + 1,
            admin_password: random_password(),
            data_dir: dir,
            ..Default::default()
        });
        save_store(&self.store);
        self.sel = Some(id);
        self.tab = Tab::Settings;
        self.draft = None;
    }

    fn cfg(&self, id: u64) -> Option<&ServerCfg> {
        self.store.servers.iter().find(|s| s.id == id)
    }

    fn running(&self, id: u64) -> bool {
        self.inst.get(&id).map(|i| i.run.is_some()).unwrap_or(false)
    }

    /// Log lines in, finished servers out, slow stops killed.
    fn poll(&mut self, ctx: &egui::Context) {
        let mut restart = Vec::new();
        for (id, inst) in self.inst.iter_mut() {
            while let Ok(l) = inst.rx.try_recv() {
                inst.push(l);
            }
            let mut ended = None;
            if let Some(r) = inst.run.as_mut() {
                match r.child.try_wait() {
                    Ok(Some(st)) => ended = Some(st.code()),
                    Ok(None) => {
                        if let Some(at) = r.stopping {
                            if at.elapsed() > Duration::from_secs(8) {
                                let _ = r.child.kill();
                            }
                        }
                    }
                    Err(_) => ended = Some(None),
                }
            }
            if let Some(code) = ended {
                let asked = inst.run.as_ref().and_then(|r| r.stopping).is_some();
                inst.run = None;
                inst.push(if asked {
                    format!("── {} ──", t("stopped", "parado"))
                } else {
                    format!(
                        "── {} ({}) ──",
                        t("the server ended by itself", "o servidor terminou sozinho"),
                        code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())
                    )
                });
                if inst.restart_after_stop {
                    inst.restart_after_stop = false;
                    restart.push(*id);
                }
            }
        }
        for id in restart {
            if let Some(c) = self.cfg(id).cloned() {
                let inst = self.inst.entry(id).or_insert_with(Inst::new);
                if let Err(e) = start(inst, &c, ctx) {
                    inst.push(format!("✖ {e}"));
                }
            }
        }
        if self.inst.values().any(|i| {
            i.run
                .as_ref()
                .map(|r| r.stopping.is_some())
                .unwrap_or(false)
        }) {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
    }

    fn any_running(&self) -> usize {
        self.inst.values().filter(|i| i.run.is_some()).count()
    }
}

fn green() -> Color32 {
    Color32::from_rgb(70, 200, 120)
}
fn amber() -> Color32 {
    Color32::from_rgb(240, 180, 60)
}
fn dim() -> Color32 {
    Color32::from_gray(150)
}
fn accent() -> Color32 {
    Color32::from_rgb(60, 140, 255)
}

fn big_button(ui: &mut egui::Ui, text: &str, fill: Color32) -> bool {
    ui.add(
        egui::Button::new(
            RichText::new(text)
                .size(15.0)
                .color(Color32::WHITE)
                .strong(),
        )
        .fill(fill)
        .min_size(Vec2::new(110.0, 34.0))
        .rounding(Rounding::same(8.0)),
    )
    .clicked()
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        set_pt(self.store.portuguese);
        self.poll(ctx);

        // closing with servers running asks first
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_close
            && self.any_running() > 0
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close = true;
        }

        egui::TopBottomPanel::top("top")
            .frame(egui::Frame::none().fill(Color32::from_rgb(22, 24, 30)).inner_margin(egui::Margin::symmetric(14.0, 10.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("SPEAK2MUCH").size(20.0).strong().color(accent()));
                    ui.label(RichText::new(t("Server", "Servidor")).size(20.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.selectable_label(self.store.portuguese, "PT").clicked() {
                            self.store.portuguese = true;
                            save_store(&self.store);
                        }
                        if ui.selectable_label(!self.store.portuguese, "EN").clicked() {
                            self.store.portuguese = false;
                            save_store(&self.store);
                        }
                        ui.separator();
                        let mut on = self.autostart_win;
                        if cfg!(windows)
                            && ui
                                .checkbox(&mut on, t("Open with Windows", "Abrir com o Windows"))
                                .on_hover_text(t(
                                    "Opens this window minimised when you sign in; servers marked \"start when this window opens\" start too.",
                                    "Abre esta janela minimizada ao iniciar sessão; os servidores marcados \"arrancar quando esta janela abre\" arrancam também.",
                                ))
                                .changed()
                        {
                            set_start_with_windows(on);
                            self.autostart_win = starts_with_windows();
                        }
                    });
                });
            });

        egui::SidePanel::left("list")
            .resizable(false)
            .exact_width(230.0)
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(26, 28, 35))
                    .inner_margin(egui::Margin::same(10.0)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(t("SERVERS ON THIS PC", "SERVIDORES NESTE PC"))
                        .size(11.5)
                        .color(dim()),
                );
                ui.add_space(4.0);
                let ids: Vec<(u64, String, u16)> = self
                    .store
                    .servers
                    .iter()
                    .map(|s| (s.id, s.name.clone(), s.port))
                    .collect();
                for (id, name, port) in ids {
                    let on = self.running(id);
                    let sel = self.sel == Some(id);
                    let (r, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 46.0),
                        egui::Sense::click(),
                    );
                    let p = ui.painter();
                    p.rect_filled(
                        r,
                        Rounding::same(8.0),
                        if sel {
                            accent().gamma_multiply(0.25)
                        } else if resp.hovered() {
                            Color32::from_gray(40)
                        } else {
                            Color32::from_gray(32)
                        },
                    );
                    p.circle_filled(
                        r.left_center() + Vec2::new(14.0, 0.0),
                        5.0,
                        if on { green() } else { Color32::from_gray(90) },
                    );
                    p.text(
                        r.left_top() + Vec2::new(28.0, 8.0),
                        egui::Align2::LEFT_TOP,
                        &name,
                        egui::FontId::proportional(14.0),
                        Color32::WHITE,
                    );
                    p.text(
                        r.left_top() + Vec2::new(28.0, 27.0),
                        egui::Align2::LEFT_TOP,
                        format!(
                            "{} · {} {}",
                            if on {
                                t("running", "a correr")
                            } else {
                                t("stopped", "parado")
                            },
                            t("port", "porta"),
                            port
                        ),
                        egui::FontId::proportional(11.5),
                        dim(),
                    );
                    if resp.clicked() {
                        self.sel = Some(id);
                        self.draft = None;
                    }
                    ui.add_space(4.0);
                }
                ui.add_space(6.0);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("+  {}", t("New server", "Novo servidor")))
                                .size(14.0),
                        )
                        .min_size(Vec2::new(ui.available_width(), 34.0)),
                    )
                    .clicked()
                {
                    self.new_server();
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            t("Version", "Versão"),
                            env!("CARGO_PKG_VERSION")
                        ))
                        .size(11.0)
                        .color(dim()),
                    );
                    if ui
                        .link(t("Where everything is kept", "Onde fica tudo guardado"))
                        .clicked()
                    {
                        open_folder(&home_dir());
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::from_rgb(18, 19, 24)).inner_margin(egui::Margin::same(16.0)))
            .show(ctx, |ui| {
                let Some(id) = self.sel.filter(|id| self.cfg(*id).is_some()) else {
                    ui.add_space(60.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(t("No server yet", "Ainda não há servidores")).size(22.0).strong());
                        ui.add_space(6.0);
                        ui.label(RichText::new(t(
                            "Make one: it gets its own port, password and folder. You can run several at once.",
                            "Cria um: fica com a sua porta, password e pasta. Podes ter vários a correr ao mesmo tempo.",
                        )).color(dim()));
                        ui.add_space(14.0);
                        if big_button(ui, t("Create a server", "Criar um servidor"), accent()) {
                            self.new_server();
                        }
                    });
                    return;
                };
                self.server_page(ui, ctx, id);
            });

        self.dialogs(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // the window is gone: stop every server cleanly (they also stop if this dies)
        for inst in self.inst.values_mut() {
            ask_stop(inst);
        }
        let until = Instant::now() + Duration::from_secs(6);
        for inst in self.inst.values_mut() {
            if let Some(r) = inst.run.as_mut() {
                while Instant::now() < until {
                    if let Ok(Some(_)) = r.child.try_wait() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                let _ = r.child.kill();
            }
        }
    }
}

impl App {
    fn server_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, id: u64) {
        let c = self.cfg(id).cloned().unwrap();
        let inst_running = self.running(id);
        let stopping = self
            .inst
            .get(&id)
            .and_then(|i| i.run.as_ref())
            .map(|r| r.stopping.is_some())
            .unwrap_or(false);
        let since = self
            .inst
            .get(&id)
            .and_then(|i| i.run.as_ref())
            .map(|r| r.since.elapsed());
        let changed = self
            .inst
            .get(&id)
            .and_then(|i| i.run.as_ref())
            .map(|r| r.cfg != c)
            .unwrap_or(false);

        // header: name, state, start / stop / restart
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(&c.name).size(22.0).strong());
                let state = if stopping {
                    RichText::new(t("stopping…", "a parar…")).color(amber())
                } else if inst_running {
                    let s = since.map(|d| d.as_secs()).unwrap_or(0);
                    RichText::new(format!(
                        "{} · {}h {:02}m · {} {}",
                        t("running", "a correr"),
                        s / 3600,
                        s / 60 % 60,
                        t("port", "porta"),
                        c.port
                    ))
                    .color(green())
                } else {
                    RichText::new(t("stopped", "parado")).color(dim())
                };
                ui.label(state.size(13.0));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if inst_running {
                    if big_button(ui, t("Stop", "Parar"), Color32::from_rgb(200, 60, 60)) {
                        if let Some(i) = self.inst.get_mut(&id) {
                            ask_stop(i);
                        }
                    }
                    if big_button(ui, t("Restart", "Reiniciar"), Color32::from_gray(70)) {
                        if let Some(i) = self.inst.get_mut(&id) {
                            i.restart_after_stop = true;
                            ask_stop(i);
                        }
                    }
                } else if big_button(ui, t("Start", "Arrancar"), green().gamma_multiply(0.85)) {
                    let inst = self.inst.entry(id).or_insert_with(Inst::new);
                    if let Err(e) = start(inst, &c, ctx) {
                        inst.push(format!("✖ {e}"));
                        self.note = Some((e, true));
                    }
                    self.tab = Tab::Console;
                }
            });
        });
        if changed {
            ui.colored_label(
                amber(),
                t(
                    "Settings changed: restart the server to use them.",
                    "Mudaste definições: reinicia o servidor para as usar.",
                ),
            );
        }
        if let Some((n, bad)) = self.note.clone() {
            ui.horizontal(|ui| {
                ui.colored_label(
                    if bad {
                        Color32::from_rgb(240, 100, 100)
                    } else {
                        green()
                    },
                    n,
                );
                if ui.small_button("✕").clicked() {
                    self.note = None;
                }
            });
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Tab::Console, t("Console", "Consola")),
                (Tab::Settings, t("Settings", "Definições")),
                (Tab::Ports, t("Ports and connecting", "Portas e ligação")),
            ] {
                if ui
                    .selectable_label(self.tab == tab, RichText::new(label).size(14.5))
                    .clicked()
                {
                    self.tab = tab;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(t("Open its folder", "Abrir a pasta")).clicked() {
                    open_folder(&c.data_dir);
                }
                if ui
                    .button(t("New privilege key", "Nova chave de privilégio"))
                    .on_hover_text(t(
                        "A one-time key: whoever uses it in the app becomes the owner (above every SUPERADMIN).",
                        "Uma chave de uso único: quem a usar na app fica dono (acima de qualquer SUPERADMIN).",
                    ))
                    .clicked()
                {
                    match privilege_key(&c) {
                        Ok(k) => self.key = Some((c.name.clone(), k)),
                        Err(e) => self.note = Some((e, true)),
                    }
                }
            });
        });
        ui.separator();
        match self.tab {
            Tab::Console => self.console(ui, id),
            Tab::Settings => self.settings(ui, id),
            Tab::Ports => self.ports(ui, &c),
        }
    }

    fn console(&mut self, ui: &mut egui::Ui, id: u64) {
        let inst = self.inst.entry(id).or_insert_with(Inst::new);
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.follow, t("Follow the end", "Seguir o fim"));
            if ui.button(t("Copy all", "Copiar tudo")).clicked() {
                let all: Vec<String> = inst.log.iter().cloned().collect();
                ui.ctx().copy_text(all.join("\n"));
            }
            if ui.button(t("Clear", "Limpar")).clicked() {
                inst.log.clear();
            }
        });
        egui::Frame::none()
            .fill(Color32::from_rgb(10, 11, 14))
            .rounding(Rounding::same(8.0))
            .stroke(Stroke::new(1.0_f32, Color32::from_gray(45)))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(self.follow)
                    .show(ui, |ui| {
                        if inst.log.is_empty() {
                            ui.label(
                                RichText::new(t(
                                    "The server's messages show here once it starts.",
                                    "As mensagens do servidor aparecem aqui quando arrancar.",
                                ))
                                .color(dim()),
                            );
                        }
                        for l in &inst.log {
                            let col = if l.contains(" ERROR ") || l.starts_with('✖') {
                                Color32::from_rgb(255, 110, 110)
                            } else if l.contains(" WARN ") {
                                amber()
                            } else if l.starts_with("──") {
                                accent()
                            } else {
                                Color32::from_gray(205)
                            };
                            ui.label(RichText::new(l).monospace().size(12.5).color(col));
                        }
                    });
            });
    }

    fn settings(&mut self, ui: &mut egui::Ui, id: u64) {
        let saved = self.cfg(id).cloned().unwrap();
        if self.draft.as_ref().map(|d| d.id != id).unwrap_or(true) {
            self.draft = Some(saved.clone());
        }
        let others: Vec<(u16, u16, String)> = self
            .store
            .servers
            .iter()
            .filter(|s| s.id != id)
            .map(|s| (s.port, s.bot_port, s.name.clone()))
            .collect();
        let mut save = false;
        let mut delete = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let d = self.draft.as_mut().unwrap();
            egui::Grid::new("cfg").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                ui.label(t("Name", "Nome"));
                ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(320.0));
                ui.end_row();
                ui.label(t("Port", "Porta"));
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut d.port).range(1024..=65000));
                    ui.label(RichText::new(t("TCP and UDP. People connect to this one.", "TCP e UDP. É a esta que as pessoas se ligam.")).color(dim()));
                });
                ui.end_row();
                ui.label(t("Bot port", "Porta dos bots"));
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut d.bot_port).range(0..=65000));
                    ui.label(RichText::new(t("0 = no bots. Usually the port + 1.", "0 = sem bots. Normalmente a porta + 1.")).color(dim()));
                });
                ui.end_row();
                ui.label(t("Admin password", "Password de admin"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut d.admin_password).desired_width(220.0));
                    if ui.small_button(t("New", "Nova")).clicked() {
                        d.admin_password = random_password();
                    }
                });
                ui.end_row();
                ui.label("");
                ui.label(RichText::new(t(
                    "Typed in the app's \"admin password\" box, it gives SUPERADMIN for that visit.",
                    "Escrita na caixa \"password de admin\" da app, dá SUPERADMIN nessa visita.",
                )).size(12.0).color(dim()));
                ui.end_row();
                ui.label(t("Server password", "Password do servidor"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut d.server_password).desired_width(220.0));
                    ui.label(RichText::new(t("empty = anyone can join", "vazia = qualquer um entra")).color(dim()));
                });
                ui.end_row();
                ui.label(t("Max people", "Máximo de pessoas"));
                ui.add(egui::DragValue::new(&mut d.max_clients).range(1..=1024));
                ui.end_row();
                ui.label(t("Folder", "Pasta"));
                ui.horizontal(|ui| {
                    let mut s = d.data_dir.display().to_string();
                    if ui.add(egui::TextEdit::singleline(&mut s).desired_width(380.0)).changed() {
                        d.data_dir = PathBuf::from(s);
                    }
                });
                ui.end_row();
                ui.label("");
                ui.label(RichText::new(t(
                    "Rooms, people, chats, files and backups live here. Copy it to move the server.",
                    "Salas, pessoas, chats, ficheiros e backups ficam aqui. Copia-a para mudar o servidor de sítio.",
                )).size(12.0).color(dim()));
                ui.end_row();
                ui.label(t("Start", "Arranque"));
                ui.checkbox(&mut d.auto_start, t("Start it when this window opens", "Arrancar quando esta janela abre"));
                ui.end_row();
                ui.label(t("More settings", "Mais definições"));
                ui.vertical(|ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut d.extra)
                            .desired_width(420.0)
                            .desired_rows(4)
                            .font(egui::TextStyle::Monospace)
                            .hint_text("S2M_WELCOME=Welcome!\nS2M_DESCRIPTION=Our server"),
                    );
                    ui.label(RichText::new(t(
                        "One KEY=value per line, the same settings as the Docker server (see the README).",
                        "Um CHAVE=valor por linha, as mesmas definições do servidor Docker (vê o README).",
                    )).size(12.0).color(dim()));
                });
                ui.end_row();
            });
            ui.add_space(10.0);
            // problems before saving
            let mut problem = None;
            if d.port == d.bot_port {
                problem = Some(t("The bot port can't be the same as the port.", "A porta dos bots não pode ser igual à porta.").to_string());
            }
            for (p, b, n) in &others {
                if d.port == *p || d.port == *b || (d.bot_port != 0 && (d.bot_port == *p || d.bot_port == *b)) {
                    problem = Some(format!("{} \"{n}\".", t("Port already used by", "Porta já usada por")));
                }
            }
            if d.name.trim().is_empty() {
                problem = Some(t("Give it a name.", "Dá-lhe um nome.").to_string());
            }
            ui.horizontal(|ui| {
                let dirty = *d != saved;
                if let Some(p) = &problem {
                    ui.colored_label(Color32::from_rgb(240, 100, 100), p);
                }
                if ui
                    .add_enabled(dirty && problem.is_none(), egui::Button::new(RichText::new(t("Save", "Guardar")).strong()).min_size(Vec2::new(100.0, 30.0)))
                    .clicked()
                {
                    save = true;
                }
                if dirty && ui.button(t("Undo", "Desfazer")).clicked() {
                    *d = saved.clone();
                }
            });
            ui.add_space(30.0);
            ui.separator();
            if ui
                .add(egui::Button::new(RichText::new(t("Remove this server from the list…", "Tirar este servidor da lista…")).color(Color32::from_rgb(240, 110, 110))).frame(false))
                .clicked()
            {
                delete = true;
            }
        });
        if save {
            let d = self.draft.clone().unwrap();
            if let Some(s) = self.store.servers.iter_mut().find(|s| s.id == id) {
                *s = d;
            }
            save_store(&self.store);
            self.note = Some((t("Saved.", "Guardado.").into(), false));
        }
        if delete {
            self.confirm_delete = Some(id);
        }
    }

    fn ports(&mut self, ui: &mut egui::Ui, c: &ServerCfg) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.label(RichText::new(t("Ports to open", "Portas a abrir")).size(17.0).strong());
            ui.add_space(4.0);
            egui::Grid::new("ports").striped(true).spacing([24.0, 8.0]).show(ui, |ui| {
                ui.label(RichText::new(t("Port", "Porta")).strong());
                ui.label(RichText::new(t("Protocol", "Protocolo")).strong());
                ui.label(RichText::new(t("What for", "Para quê")).strong());
                ui.end_row();
                ui.label(RichText::new(c.port.to_string()).monospace().size(15.0));
                ui.label("TCP");
                ui.label(t("The app connects here (chat, rooms, everything). Required.", "A app liga-se aqui (chat, salas, tudo). Obrigatória."));
                ui.end_row();
                ui.label(RichText::new(c.port.to_string()).monospace().size(15.0));
                ui.label("UDP");
                ui.label(t("Voice. Required.", "Voz. Obrigatória."));
                ui.end_row();
                if c.bot_port != 0 {
                    ui.label(RichText::new(c.bot_port.to_string()).monospace().size(15.0));
                    ui.label("TCP");
                    ui.label(t("Bots. Only if bots run on other machines.", "Bots. Só se os bots correrem noutras máquinas."));
                    ui.end_row();
                }
            });
            ui.add_space(16.0);
            ui.label(RichText::new(t("1. Windows Firewall (this PC)", "1. Firewall do Windows (este PC)")).size(15.0).strong());
            ui.label(t(
                "The installer already allows the server program. If you skipped that, or Windows asks, allow it here (asks for administrator rights once; covers every server on this PC):",
                "O instalador já autoriza o programa do servidor. Se saltaste esse passo, ou o Windows perguntar, autoriza aqui (pede direitos de administrador uma vez; serve para todos os servidores deste PC):",
            ));
            if ui.button(t("Allow the server in Windows Firewall", "Autorizar o servidor na Firewall do Windows")).clicked() {
                self.note = Some(match firewall_rule() {
                    Ok(()) => (t("Firewall rule added.", "Regra da firewall criada.").into(), false),
                    Err(e) => (e, true),
                });
            }
            ui.add_space(14.0);
            ui.label(RichText::new(t("2. Your router (only for people outside your home)", "2. O teu router (só para quem está fora de tua casa)")).size(15.0).strong());
            let ip = self.ip.clone().unwrap_or_else(|| "?".into());
            ui.label(format!(
                "{} {} {} {}{}",
                t("In the router's settings, look for \"Port forwarding\" (or NAT / Virtual server) and send", "Nas definições do router, procura \"Port forwarding\" (ou NAT / Servidor virtual) e encaminha"),
                c.port,
                t("TCP and UDP to this PC:", "TCP e UDP para este PC:"),
                ip,
                if c.bot_port != 0 {
                    format!(" ({} {} TCP {})", t("and", "e"), c.bot_port, t("for outside bots", "para bots de fora"))
                } else {
                    String::new()
                }
            ));
            ui.label(RichText::new(t(
                "Tip: give this PC a fixed address in the router (DHCP reservation), or the forwarding breaks when the address changes.",
                "Dica: dá a este PC um endereço fixo no router (reserva DHCP), senão o encaminhamento deixa de funcionar quando o endereço muda.",
            )).color(dim()));
            ui.add_space(14.0);
            ui.label(RichText::new(t("3. How people connect", "3. Como as pessoas se ligam")).size(15.0).strong());
            egui::Grid::new("addr").spacing([16.0, 6.0]).show(ui, |ui| {
                ui.label(t("On this PC", "Neste PC"));
                addr(ui, &format!("localhost:{}", c.port));
                ui.end_row();
                ui.label(t("At home (same network)", "Em casa (mesma rede)"));
                addr(ui, &format!("{ip}:{}", c.port));
                ui.end_row();
                ui.label(t("From outside", "De fora"));
                ui.label(format!(
                    "{}:{}  {}",
                    t("<your public address or domain>", "<o teu endereço público ou domínio>"),
                    c.port,
                    t("(search \"what is my IP\")", "(pesquisa \"qual é o meu IP\")")
                ));
                ui.end_row();
            });
            ui.add_space(8.0);
            ui.label(RichText::new(t(
                "Each server on this PC needs its own port. Several servers = open each one's ports.",
                "Cada servidor neste PC precisa da sua porta. Vários servidores = abrir as portas de cada um.",
            )).color(dim()));
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some((name, key)) = self.key.clone() {
            let mut open = true;
            egui::Window::new(t("New privilege key", "Nova chave de privilégio"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(format!("{} — {name}", t("Server", "Servidor")));
                    ui.add_space(6.0);
                    ui.label(RichText::new(&key).monospace().size(20.0).strong().color(accent()));
                    ui.add_space(6.0);
                    if ui.button(t("Copy", "Copiar")).clicked() {
                        ui.ctx().copy_text(key.clone());
                    }
                    ui.add_space(6.0);
                    ui.label(t(
                        "In the app: click the server's name > Use privilege key. It works once; whoever uses it becomes the owner. The server must be running.",
                        "Na app: clica no nome do servidor > Usar chave de privilégio. Funciona uma vez; quem a usar fica dono. O servidor tem de estar a correr.",
                    ));
                });
            if !open {
                self.key = None;
            }
        }
        if let Some(id) = self.confirm_delete {
            let name = self.cfg(id).map(|c| c.name.clone()).unwrap_or_default();
            egui::Window::new(t("Remove server", "Tirar servidor"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "{} \"{name}\" {}",
                        t("Take", "Tirar"),
                        t("off this list?", "desta lista?")
                    ));
                    ui.label(RichText::new(t(
                        "It stops if it's running. Its folder (rooms, people, chats) stays on the disk; delete it yourself if you want it gone.",
                        "Se estiver a correr, pára. A pasta dele (salas, pessoas, chats) fica no disco; apaga-a tu se quiseres que desapareça.",
                    )).color(dim()));
                    ui.horizontal(|ui| {
                        if ui.button(RichText::new(t("Remove", "Tirar")).color(Color32::from_rgb(240, 110, 110))).clicked() {
                            if let Some(i) = self.inst.get_mut(&id) {
                                ask_stop(i);
                            }
                            self.store.servers.retain(|s| s.id != id);
                            save_store(&self.store);
                            self.sel = self.store.servers.first().map(|s| s.id);
                            self.draft = None;
                            self.confirm_delete = None;
                        }
                        if ui.button(t("Cancel", "Cancelar")).clicked() {
                            self.confirm_delete = None;
                        }
                    });
                });
        }
        if self.confirm_close {
            let n = self.any_running();
            egui::Window::new(t("Close", "Fechar"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "{n} {}",
                        t(
                            "server(s) running. Closing this window stops them.",
                            "servidor(es) a correr. Fechar esta janela pára-os."
                        )
                    ));
                    ui.horizontal(|ui| {
                        if ui.button(t("Minimise instead", "Minimizar")).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            self.confirm_close = false;
                        }
                        if ui
                            .button(
                                RichText::new(t("Stop them and close", "Parar e fechar"))
                                    .color(Color32::from_rgb(240, 110, 110)),
                            )
                            .clicked()
                        {
                            self.allow_close = true;
                            self.confirm_close = false;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.button(t("Cancel", "Cancelar")).clicked() {
                            self.confirm_close = false;
                        }
                    });
                });
        }
    }
}

fn addr(ui: &mut egui::Ui, a: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(a).monospace().size(14.0));
        if ui.small_button(t("Copy", "Copiar")).clicked() {
            ui.ctx().copy_text(a.to_string());
        }
    });
}

/// `speak2much-server privilege-key` for this server's folder.
fn privilege_key(c: &ServerCfg) -> Result<String, String> {
    let mut cmd = Command::new(server_exe());
    cmd.arg("privilege-key").envs(env_for(c));
    #[cfg(windows)]
    cmd.creation_flags(NO_WINDOW);
    let out = cmd.output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .find_map(|l| l.split("New privilege key:").nth(1))
        .map(|k| k.trim().to_string())
        .ok_or_else(|| {
            t(
                "The server didn't give a key.",
                "O servidor não deu nenhuma chave.",
            )
            .to_string()
        })
}

fn main() -> eframe::Result<()> {
    let icon = image::load_from_memory(include_bytes!("../icon.png"))
        .ok()
        .map(|i| {
            let i = i.to_rgba8();
            egui::IconData {
                width: i.width(),
                height: i.height(),
                rgba: i.into_raw(),
            }
        });
    let mut vp = egui::ViewportBuilder::default()
        .with_title("SPEAK2MUCH Server")
        .with_inner_size([1060.0, 700.0])
        .with_min_inner_size([820.0, 520.0]);
    if let Some(i) = icon {
        vp = vp.with_icon(std::sync::Arc::new(i));
    }
    eframe::run_native(
        "SPEAK2MUCH Server",
        eframe::NativeOptions {
            viewport: vp,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

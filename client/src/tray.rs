//! Icon in the Windows tray (next to the clock): the mascot's line drawing,
//! grey when connected, blue while you talk, crossed in red when muted.
//! Right-click: show, mute microphone, mute speakers, quit. Elsewhere it does nothing.

use crossbeam_channel::{unbounded, Receiver};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrayState {
    /// not in a server
    Off,
    Idle,
    Talking,
    Muted,
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrayCmd {
    Show,
    ToggleMic,
    ToggleSpeaker,
    Quit,
}

pub struct Tray {
    #[allow(dead_code)]
    rx: Receiver<TrayCmd>,
    last: Option<(TrayState, bool, bool)>,
    #[cfg(windows)]
    imp: Option<imp::Tray>,
}

/// Line drawing tinted to `rgb`; `slash` draws a red line across.
#[allow(dead_code)]
pub fn icon_rgba(rgb: [u8; 3], alpha: f32, slash: bool) -> (Vec<u8>, u32, u32) {
    let img = image::load_from_memory(include_bytes!("../assets/tray-32.png"))
        .map(|i| i.to_rgba8())
        .unwrap_or_else(|_| image::RgbaImage::new(32, 32));
    let (w, h) = img.dimensions();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for (x, y, p) in img.enumerate_pixels() {
        let a = (p[3] as f32 * alpha) as u8;
        // the red line: top right to bottom left, 3 px wide
        let on_slash =
            slash && ((x as i32 + y as i32) - (w as i32 - 1)).abs() <= 1 && x >= 3 && x < w - 3;
        if on_slash {
            out.extend_from_slice(&[226, 75, 74, 255]);
        } else {
            out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
        }
    }
    (out, w, h)
}

impl Tray {
    /// `hwnd` is the main window (Windows), used to bring it back from the tray.
    pub fn new(hwnd: Option<isize>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, rx) = unbounded();
        #[cfg(windows)]
        {
            let imp = imp::Tray::new(hwnd, tx, wake);
            Self {
                rx,
                last: None,
                imp,
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (hwnd, tx, wake);
            Self { rx, last: None }
        }
    }

    /// The tray exists (Windows, and it could be created).
    pub fn available(&self) -> bool {
        #[cfg(windows)]
        {
            self.imp.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn set_state(&mut self, st: TrayState, mic_muted: bool, speaker_muted: bool, tip: &str) {
        let now = (st, mic_muted, speaker_muted);
        if self.last == Some(now) {
            return;
        }
        self.last = Some(now);
        #[cfg(windows)]
        if let Some(t) = &self.imp {
            t.set(st, mic_muted, speaker_muted, tip);
        }
        #[cfg(not(windows))]
        let _ = tip;
    }

    pub fn poll(&self) -> Vec<TrayCmd> {
        self.rx.try_iter().collect()
    }

    /// Hides the window (it stays in the tray).
    pub fn hide_window(&self) {
        #[cfg(windows)]
        if let Some(t) = &self.imp {
            imp::show(t.hwnd, false);
        }
    }

    /// Takes the icon away (setting turned off).
    pub fn remove(&mut self) {
        #[cfg(windows)]
        {
            self.imp = None;
        }
        self.last = None;
    }
}

#[cfg(windows)]
mod imp {
    use super::{icon_rgba, TrayCmd, TrayState};
    use crossbeam_channel::Sender;
    use tray_icon::menu::{
        CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem,
    };
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };

    pub struct Tray {
        icon: TrayIcon,
        mic: CheckMenuItem,
        spk: CheckMenuItem,
        pub hwnd: Option<isize>,
    }

    pub fn show(hwnd: Option<isize>, visible: bool) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOW,
        };
        let Some(h) = hwnd else { return };
        let h = h as windows_sys::Win32::Foundation::HWND;
        unsafe {
            if visible {
                ShowWindow(h, SW_SHOW);
                if IsIconic(h) != 0 {
                    ShowWindow(h, SW_RESTORE);
                }
                SetForegroundWindow(h);
            } else {
                ShowWindow(h, SW_HIDE);
            }
        }
    }

    fn icon(st: TrayState) -> Option<Icon> {
        let (rgba, w, h) = match st {
            TrayState::Off => icon_rgba([200, 200, 200], 0.55, false),
            TrayState::Idle => icon_rgba([215, 215, 215], 1.0, false),
            TrayState::Talking => icon_rgba([59, 142, 234], 1.0, false),
            TrayState::Muted => icon_rgba([200, 200, 200], 0.9, true),
        };
        Icon::from_rgba(rgba, w, h).ok()
    }

    impl Tray {
        pub fn new(
            hwnd: Option<isize>,
            tx: Sender<TrayCmd>,
            wake: impl Fn() + Send + Sync + 'static,
        ) -> Option<Self> {
            let t = crate::i18n::t;
            let menu = Menu::new();
            let show_item = MenuItem::new(t("Show SPEAK2MUCH"), true, None);
            let mic = CheckMenuItem::new(t("Mute microphone"), true, false, None);
            let spk = CheckMenuItem::new(t("Mute speakers"), true, false, None);
            let quit = MenuItem::new(t("Quit"), true, None);
            let (sep1, sep2) = (
                PredefinedMenuItem::separator(),
                PredefinedMenuItem::separator(),
            );
            let items: [&dyn IsMenuItem; 6] = [&show_item, &sep1, &mic, &spk, &sep2, &quit];
            menu.append_items(&items).ok()?;
            let icon = TrayIconBuilder::new()
                .with_icon(icon(TrayState::Off)?)
                .with_tooltip("SPEAK2MUCH")
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .build()
                .ok()?;
            let wake = std::sync::Arc::new(wake);
            // events arrive on the UI thread's message loop; the window is shown right
            // here, so it comes back even if the app isn't drawing while hidden
            let (tx1, w1) = (tx.clone(), wake.clone());
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                let open = matches!(
                    e,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    }
                );
                if open {
                    show(hwnd, true);
                    let _ = tx1.send(TrayCmd::Show);
                    w1();
                }
            }));
            let ids = (
                show_item.id().clone(),
                mic.id().clone(),
                spk.id().clone(),
                quit.id().clone(),
            );
            MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
                let cmd = if e.id == ids.0 {
                    show(hwnd, true);
                    TrayCmd::Show
                } else if e.id == ids.1 {
                    TrayCmd::ToggleMic
                } else if e.id == ids.2 {
                    TrayCmd::ToggleSpeaker
                } else if e.id == ids.3 {
                    // the app may not be drawing while hidden: show it so it can close properly
                    show(hwnd, true);
                    TrayCmd::Quit
                } else {
                    return;
                };
                let _ = tx.send(cmd);
                wake();
            }));
            Some(Self {
                icon,
                mic,
                spk,
                hwnd,
            })
        }

        pub fn set(&self, st: TrayState, mic_muted: bool, speaker_muted: bool, tip: &str) {
            let _ = self.icon.set_icon(icon(st));
            let _ = self.icon.set_tooltip(Some(tip));
            self.mic.set_checked(mic_muted);
            self.spk.set_checked(speaker_muted);
        }
    }
}

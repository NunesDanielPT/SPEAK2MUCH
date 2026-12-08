//! Global hotkeys (work while the window is in the background, e.g. in game).
//! On Windows it polls GetAsyncKeyState every 5 ms.

use crate::audio::AudioShared;
use crate::config::{Binding, HotkeyAction};
use crossbeam_channel::Sender;
use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub struct Hotkeys {
    pub bindings: Arc<RwLock<(HashMap<HotkeyAction, Binding>, bool)>>,
    capture: Arc<Mutex<CaptureState>>,
}

#[derive(Default)]
enum CaptureState {
    #[default]
    Idle,
    Waiting(Vec<u16>),
    Done(Option<Binding>),
}

impl Hotkeys {
    pub fn start(
        audio: Arc<AudioShared>,
        events: Sender<HotkeyAction>,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let bindings = Arc::new(RwLock::new((HashMap::new(), false)));
        let capture = Arc::new(Mutex::new(CaptureState::Idle));
        let (b, c) = (bindings.clone(), capture.clone());
        std::thread::Builder::new()
            .name("s2m-hotkeys".into())
            .spawn(move || poll_loop(b, c, audio, events, wake))
            .ok();
        Self { bindings, capture }
    }

    pub fn set(&self, map: HashMap<HotkeyAction, Binding>, exact: bool) {
        *self.bindings.write() = (map, exact);
    }

    pub fn begin_capture(&self) {
        *self.capture.lock() = CaptureState::Waiting(vec![]);
    }
    pub fn cancel_capture(&self) {
        *self.capture.lock() = CaptureState::Idle;
    }
    /// Some(Some(b)) = captured; Some(None) = cancelled (Esc)
    pub fn take_capture(&self) -> Option<Option<Binding>> {
        let mut c = self.capture.lock();
        if let CaptureState::Done(_) = *c {
            if let CaptureState::Done(b) = std::mem::take(&mut *c) {
                return Some(b);
            }
        }
        None
    }
}

#[cfg(windows)]
fn key_down(vk: u16) -> bool {
    unsafe {
        (windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk as i32) as u16
            & 0x8000)
            != 0
    }
}
#[cfg(not(windows))]
fn key_down(_vk: u16) -> bool {
    false
}

/// keys considered for capture / "exact match"
fn scannable(vk: u16) -> bool {
    // ignore left/right mouse buttons and generic modifiers (use L/R)
    !matches!(vk, 0x01 | 0x02 | 0x10 | 0x11 | 0x12 | 0x00 | 0xFF)
}

fn poll_loop(
    bindings: Arc<RwLock<(HashMap<HotkeyAction, Binding>, bool)>>,
    capture: Arc<Mutex<CaptureState>>,
    audio: Arc<AudioShared>,
    events: Sender<HotkeyAction>,
    wake: impl Fn(),
) {
    let mut prev: HashMap<HotkeyAction, bool> = HashMap::new();
    let mut down = vec![false; 256];
    loop {
        std::thread::sleep(std::time::Duration::from_millis(5));
        for vk in 1u16..255 {
            down[vk as usize] = scannable(vk) && key_down(vk);
        }
        let pressed: Vec<u16> = (1u16..255).filter(|v| down[*v as usize]).collect();

        // ---- capturing a new combination
        {
            let mut c = capture.lock();
            if let CaptureState::Waiting(acc) = &mut *c {
                if pressed == [0x1B] {
                    *c = CaptureState::Done(None);
                    wake();
                    continue;
                }
                for k in &pressed {
                    if !acc.contains(k) {
                        acc.push(*k);
                    }
                }
                if pressed.is_empty() && !acc.is_empty() {
                    let mut keys = acc.clone();
                    keys.sort_by_key(|k| (!is_modifier(*k), *k));
                    *c = CaptureState::Done(Some(Binding(keys)));
                    wake();
                }
                continue; // no actions fire while capturing
            }
        }

        let guard = bindings.read();
        let (map, exact) = (&guard.0, guard.1);
        for (action, b) in map.iter() {
            if b.0.is_empty() {
                continue;
            }
            let mut active =
                b.0.iter()
                    .all(|k| down.get(*k as usize).copied().unwrap_or(false) || key_down(*k));
            if active && exact {
                active = pressed.iter().all(|k| b.0.contains(k));
            }
            let was = prev.insert(*action, active).unwrap_or(false);
            match action {
                HotkeyAction::PushToTalk => audio.ptt_down.store(active, Ordering::Relaxed),
                HotkeyAction::PushToMute => audio.push_to_mute.store(active, Ordering::Relaxed),
                a => {
                    if active && !was {
                        let _ = events.send(*a);
                        wake();
                    }
                }
            }
        }
        if !map
            .get(&HotkeyAction::PushToTalk)
            .map(|b| !b.0.is_empty())
            .unwrap_or(false)
        {
            audio.ptt_down.store(false, Ordering::Relaxed);
        }
    }
}

fn is_modifier(vk: u16) -> bool {
    matches!(vk, 0xA0..=0xA5 | 0x5B | 0x5C)
}

pub fn binding_label(b: &Binding) -> String {
    if b.0.is_empty() {
        return "—".into();
    }
    b.0.iter()
        .map(|k| vk_name(*k))
        .collect::<Vec<_>>()
        .join(" + ")
}

pub fn vk_name(vk: u16) -> String {
    let s = match vk {
        0x04 => crate::i18n::t("Mouse middle"),
        0x05 => crate::i18n::t("Mouse 4"),
        0x06 => crate::i18n::t("Mouse 5"),
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => "Pause",
        0x14 => "Caps Lock",
        0x1B => "Esc",
        0x20 => crate::i18n::t("Space"),
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => crate::i18n::t("Left arrow"),
        0x26 => crate::i18n::t("Up arrow"),
        0x27 => crate::i18n::t("Right arrow"),
        0x28 => crate::i18n::t("Down arrow"),
        0x2C => "Print Screen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x5B => crate::i18n::t("Left Win"),
        0x5C => crate::i18n::t("Right Win"),
        0x5D => "Menu",
        0x60..=0x69 => return format!("Num {}", vk - 0x60),
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        0x90 => "Num Lock",
        0x91 => "Scroll Lock",
        0xA0 => crate::i18n::t("Left Shift"),
        0xA1 => crate::i18n::t("Right Shift"),
        0xA2 => crate::i18n::t("Left Ctrl"),
        0xA3 => crate::i18n::t("Right Ctrl"),
        0xA4 => crate::i18n::t("Left Alt"),
        0xA5 => "Alt Gr",
        0xBA => "Ç",
        0xBB => "+",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "~",
        0xC0 => "º",
        0xDB => "'",
        0xDC => "\\",
        0xDD => "«",
        0xDE => "´",
        0xE2 => "<",
        0x30..=0x39 | 0x41..=0x5A => return (vk as u8 as char).to_string(),
        _ => return format!("0x{vk:02X}"),
    };
    s.to_string()
}

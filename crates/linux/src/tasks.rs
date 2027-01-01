//! Open windows, from KWin's Plasma window-management protocol: what the Windows shell reads with
//! EnumWindows and the shell hook.

use crate::App;
use smithay_client_toolkit::dispatch2::Dispatch2;
use std::collections::HashMap;
use wayland_client::{Connection, Proxy, QueueHandle};
use wayland_protocols_plasma::plasma_window_management::client::{
    org_kde_plasma_window::{self, OrgKdePlasmaWindow},
    org_kde_plasma_window_management::{self, OrgKdePlasmaWindowManagement},
};

pub const ACTIVE: u32 = 0x1;
pub const MINIMIZED: u32 = 0x2;
pub const DEMANDS_ATTENTION: u32 = 0x80;
pub const SKIP_TASKBAR: u32 = 0x1000;

#[derive(Clone, Debug, Default)]
pub struct Win {
    pub title: String,
    pub app_id: String,
    pub icon: String,
    pub state: u32,
    pub pid: u32,
    pub ready: bool,
    pub handle: Option<OrgKdePlasmaWindow>,
}

impl Win {
    pub fn shown(&self) -> bool {
        self.ready && self.state & SKIP_TASKBAR == 0
    }
}

#[derive(Default)]
pub struct Windows {
    pub all: HashMap<String, Win>,
    /// In the order they were opened.
    pub order: Vec<String>,
    pub manager: Option<OrgKdePlasmaWindowManagement>,
}

impl Windows {
    pub fn active(&self) -> Option<&str> {
        self.all.iter().find(|(_, w)| w.state & ACTIVE != 0).map(|(k, _)| k.as_str())
    }
    pub fn activate(&self, uuid: &str) {
        if let Some(h) = self.all.get(uuid).and_then(|w| w.handle.as_ref()) {
            h.set_state(ACTIVE | MINIMIZED, ACTIVE);
        }
    }
    pub fn minimize(&self, uuid: &str) {
        if let Some(h) = self.all.get(uuid).and_then(|w| w.handle.as_ref()) {
            h.set_state(MINIMIZED, MINIMIZED);
        }
    }
    /// The processes behind these windows, without the desktop's own and the bar.
    pub fn processes(&self, windows: &[String]) -> Vec<u32> {
        let mut v: Vec<u32> = windows.iter().filter_map(|u| self.all.get(u)).map(|w| w.pid).filter(|p| killable(*p)).collect();
        v.sort();
        v.dedup();
        v
    }
    pub fn close(&self, uuid: &str) {
        if let Some(h) = self.all.get(uuid).and_then(|w| w.handle.as_ref()) {
            h.close();
        }
    }
}

/// An X11 window without a process of its own may carry that of Xwayland or KWin: ending those would
/// end the whole session.
fn killable(pid: u32) -> bool {
    if pid <= 1 || pid == std::process::id() || pid > i32::MAX as u32 {
        return false;
    }
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    !name.is_empty() && !["kwin_wayland", "kwin_x11", "Xwayland", "plasmashell", "ksmserver", "systemd", "ksmserver-logou", "kded6"].contains(&name.trim())
}

pub struct Manager;
pub struct WinData(pub String);

impl Dispatch2<OrgKdePlasmaWindowManagement, App> for Manager {
    fn event(&self, app: &mut App, wm: &OrgKdePlasmaWindowManagement, e: org_kde_plasma_window_management::Event, _: &Connection, qh: &QueueHandle<App>) {
        use org_kde_plasma_window_management::Event;
        match e {
            Event::WindowWithUuid { uuid, .. } => track(app, wm, qh, uuid, None),
            // Before version 13 only the number is sent.
            Event::Window { id } if wm.version() < 13 => track(app, wm, qh, id.to_string(), Some(id)),
            _ => {}
        }
    }
}

fn track(app: &mut App, wm: &OrgKdePlasmaWindowManagement, qh: &QueueHandle<App>, uuid: String, id: Option<u32>) {
    if app.windows.all.contains_key(&uuid) {
        return;
    }
    let handle = match id {
        Some(id) => wm.get_window(id, qh, WinData(uuid.clone())),
        None => wm.get_window_by_uuid(uuid.clone(), qh, WinData(uuid.clone())),
    };
    app.windows.all.insert(uuid.clone(), Win { handle: Some(handle), ..Default::default() });
    app.windows.order.push(uuid);
}

impl Dispatch2<OrgKdePlasmaWindow, App> for WinData {
    fn event(&self, app: &mut App, h: &OrgKdePlasmaWindow, e: org_kde_plasma_window::Event, _: &Connection, _: &QueueHandle<App>) {
        use org_kde_plasma_window::Event;
        let uuid = &self.0;
        let gone = matches!(e, Event::Unmapped);
        if gone {
            app.windows.all.remove(uuid);
            app.windows.order.retain(|u| u != uuid);
            if h.version() >= 4 {
                h.destroy();
            }
            app.changed();
            return;
        }
        let Some(w) = app.windows.all.get_mut(uuid) else { return };
        let before = (w.title.clone(), w.app_id.clone(), w.state, w.ready, w.icon.clone());
        match e {
            Event::TitleChanged { title } => w.title = title,
            Event::AppIdChanged { app_id } => w.app_id = app_id,
            Event::StateChanged { flags } => w.state = flags,
            Event::PidChanged { pid } => w.pid = pid,
            Event::ThemedIconNameChanged { name } => w.icon = name,
            Event::InitialState => w.ready = true,
            _ => {}
        }
        // A title that changes every second (a clock in a terminal) need not redraw the bar.
        if before.1 != w.app_id || before.2 != w.state || before.3 != w.ready || before.4 != w.icon {
            app.changed();
        }
    }
}

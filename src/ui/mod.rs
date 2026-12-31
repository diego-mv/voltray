//! Window, message loop and state. Drawing lives in `panel`, the icon in `tray`.

mod canvas;
mod panel;
mod tray;

use crate::config::{Config, Theme};
use crate::domain::{Kind, Reading, Store};
use crate::i18n::Text;
use crate::system;
use canvas::Canvas;
use panel::{Action, Hit, Palette, Scene, Setting, View};
use std::cell::RefCell;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use tray::{Look, Tray};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("VoltrayPanel");
const READINGS: u32 = WM_APP + 2;
const OPEN: u32 = WM_APP + 3;
const TIMER_REVEAL: usize = 1;
const TIMER_REFRESH: usize = 2;
const REVEAL: f32 = 0.28;
const MARGIN: i32 = 12;

enum Request {
    Poll,
    Interval(Duration),
}

struct App {
    hwnd: HWND,
    config: Config,
    store: Store,
    tray: Tray,
    worker: Sender<Request>,
    taskbar_created: u32,
    polling: bool,
    last_poll: Option<Instant>,

    view: View,
    canvas: Option<Canvas>,
    hits: Vec<Hit>,
    hover: Option<Action>,
    focus: Option<Action>,
    rename: Option<(String, String)>,
    scroll: f32,
    opened: Instant,
    closed: Instant,
    autostart: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` with the state borrowed. Win32 calls that send messages back to this
/// window must stay outside of it: re-entrant calls find the state busy and are skipped.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn run(poll: fn() -> Vec<Reading>, config: Config) -> Result<()> {
    unsafe {
        // Held until exit. A second launch opens the running panel instead.
        let _mutex = CreateMutexW(None, false, w!("Local\\VoltraySingleInstance"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(hwnd) = FindWindowW(CLASS, None) {
                _ = AllowSetForegroundWindow(ASFW_ANY);
                _ = PostMessageW(Some(hwnd), OPEN, WPARAM(0), LPARAM(0));
            }
            return Ok(());
        }
        _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST, CLASS, w!("Voltray"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None,
        )?;

        let (worker, requests) = channel();
        let interval = minutes(config.refresh_minutes);
        let target = hwnd.0 as isize;
        std::thread::spawn(move || poll_loop(target, requests, interval, poll));
        let now = Instant::now();
        let app = App {
            hwnd,
            config,
            store: Store::default(),
            tray: Tray::new(hwnd),
            worker,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            polling: true,
            last_poll: None,
            view: View::Devices,
            canvas: None,
            hits: vec![],
            hover: None,
            focus: None,
            rename: None,
            scroll: 0.0,
            opened: now,
            closed: now,
            autostart: false,
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        with(App::update_tray);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }
}

fn minutes(n: u32) -> Duration {
    Duration::from_secs(n.clamp(1, 24 * 60) as u64 * 60)
}

fn poll_loop(hwnd: isize, requests: Receiver<Request>, mut interval: Duration, poll: fn() -> Vec<Reading>) {
    loop {
        let readings = Box::into_raw(Box::new(poll()));
        unsafe {
            let hwnd = HWND(hwnd as _);
            if PostMessageW(Some(hwnd), READINGS, WPARAM(0), LPARAM(readings as isize)).is_err() {
                drop(Box::from_raw(readings));
                return;
            }
        }
        loop {
            match requests.recv_timeout(interval) {
                Ok(Request::Interval(i)) => interval = i,
                Ok(Request::Poll) | Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

impl App {
    fn dark(&self) -> bool {
        match self.config.theme {
            Theme::System => system::apps_use_dark(),
            Theme::Light => false,
            Theme::Dark => true,
        }
    }

    fn accent(&self) -> u32 {
        self.config.accent_rgb().unwrap_or_else(system::accent)
    }

    fn poll(&mut self) {
        if !self.polling {
            self.polling = true;
            _ = self.worker.send(Request::Poll);
        }
        self.redraw();
    }

    fn receive(&mut self, readings: Vec<Reading>) {
        self.polling = false;
        self.last_poll = Some(Instant::now());
        self.store.apply(readings, Instant::now());
        let alerts = match self.config.alert_at {
            0 => vec![],
            t => self.store.take_alerts(t),
        };
        self.update_tray();
        for r in alerts {
            let prefs = self.config.devices.get(&r.id);
            if prefs.is_some_and(|p| p.hidden) {
                continue;
            }
            let name = prefs.and_then(|p| p.name.clone()).unwrap_or(r.name);
            let t = self.config.language.text();
            self.tray.notify(t.low_battery, &(t.low_battery_detail)(&name, r.level));
        }
    }

    fn update_tray(&mut self) {
        let devices = self.config.arrange(&self.store.devices);
        let picked = self.config.tray_pick(&devices).map(|d| &d.reading);
        let ink = if system::taskbar_is_dark() { 0xffffff } else { 0x1a1a1a };
        let fill = match picked {
            Some(r) if r.charging => panel::CHARGING,
            Some(r) if r.level <= self.config.alert_at.max(10) => panel::LOW,
            _ => ink,
        };
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
        let look = Look { style: self.config.tray_style, level: picked.map(|r| r.level), fill, ink, size };
        let lines: Vec<String> = devices
            .iter()
            .filter(|d| d.online)
            .map(|d| format!("{}: {}%", d.reading.name, d.reading.level))
            .collect();
        let tip = if lines.is_empty() { "Voltray".into() } else { lines.join("\n") };
        self.tray.update(look, tip);
    }

    fn redraw(&self) {
        unsafe { _ = InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd) as f32 / 96.0 }
    }

    fn client(&self) -> (i32, i32) {
        let mut r = RECT::default();
        unsafe { _ = GetClientRect(self.hwnd, &mut r) };
        (r.right, r.bottom)
    }

    fn content_height(&self) -> f32 {
        panel::content_height(self.view, &self.config, self.config.arrange(&self.store.devices).len())
    }

    fn max_scroll(&self) -> f32 {
        (self.content_height() - self.client().1 as f32 / self.scale()).max(0.0)
    }

    fn reveal(&self) -> f32 {
        let t = (self.opened.elapsed().as_secs_f32() / REVEAL).min(1.0);
        1.0 - (1.0 - t).powi(3)
    }

    fn paint(&mut self) {
        let (w, h) = self.client();
        if w == 0 || h == 0 {
            return;
        }
        let scale = self.scale();
        if self.canvas.is_none() {
            self.canvas = Canvas::new(self.hwnd, w as u32, h as u32, scale * 96.0).ok();
        }
        let Some(canvas) = &self.canvas else { return };
        let devices = self.config.arrange(&self.store.devices);
        let scene = Scene {
            view: self.view,
            config: &self.config,
            devices: &devices,
            palette: Palette::new(self.dark(), self.accent(), self.config.transparency),
            hover: self.hover.clone(),
            focus: self.focus.clone(),
            rename: self.rename.as_ref().map(|(id, text)| (id.as_str(), text.as_str())),
            polling: self.polling,
            autostart: self.autostart,
            reveal: self.reveal(),
            scroll: self.scroll,
            height: h as f32 / scale,
        };
        self.hits = scene.draw(canvas);
        if canvas.end().is_err() {
            self.canvas = None;
            self.redraw();
        }
    }

    fn hit(&self, lparam: LPARAM) -> Option<Action> {
        let s = self.scale();
        let (x, y) = point(lparam);
        let (x, y) = (x as f32 / s, y as f32 / s);
        self.hits.iter().find(|h| h.rect.contains(x, y)).map(|h| h.action.clone())
    }

    fn set_hover(&mut self, action: Option<Action>) {
        if self.hover != action {
            self.hover = action;
            self.redraw();
        }
    }

    fn move_focus(&mut self, back: bool) {
        let n = self.hits.len();
        if n == 0 {
            return;
        }
        let now = self.focus.as_ref().and_then(|f| self.hits.iter().position(|h| h.action == *f));
        let next = match (now, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.focus = Some(self.hits[next].action.clone());
        self.redraw();
    }

    fn finish_rename(&mut self, keep: bool) {
        if let Some((id, text)) = self.rename.take() {
            if keep {
                let text = text.trim();
                self.config.prefs(&id).name = (!text.is_empty()).then(|| text.to_string());
                self.changed();
            }
            self.redraw();
        }
    }

    fn changed(&mut self) {
        self.config.save();
        self.update_tray();
        self.redraw();
    }

    fn set(&mut self, setting: Setting) {
        let c = &mut self.config;
        match setting {
            Setting::Language(v) => c.language = v,
            Setting::Theme(v) => c.theme = v,
            Setting::Accent(v) => c.accent = v.into(),
            Setting::Layout(v) => c.layout = v,
            Setting::Compact(v) => c.compact = v,
            Setting::Transparency(v) => c.transparency = v,
            Setting::TrayStyle(v) => c.tray_style = v,
            Setting::AlertAt(v) => c.alert_at = v,
            Setting::RefreshMinutes(v) => {
                c.refresh_minutes = v;
                _ = self.worker.send(Request::Interval(minutes(v)));
            }
            Setting::ShowOffline(v) => c.show_offline = v,
            Setting::Autostart(v) => {
                system::set_autostart(v);
                self.autostart = system::autostart();
            }
            Setting::UnhideAll => c.devices.values_mut().for_each(|p| p.hidden = false),
        }
        // The action under the pointer now means something else.
        self.hover = None;
        self.focus = None;
        self.changed();
    }
}

fn point(lparam: LPARAM) -> (i32, i32) {
    ((lparam.0 & 0xffff) as i16 as i32, (lparam.0 >> 16 & 0xffff) as i16 as i32)
}

fn visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

fn open(hwnd: HWND, view: View) {
    let stale = with(|a| {
        a.view = view;
        a.scroll = 0.0;
        a.hover = None;
        a.focus = None;
        a.opened = Instant::now();
        a.autostart = system::autostart();
        a.last_poll.is_none_or(|t| t.elapsed() > Duration::from_secs(20))
    });
    let mut cursor = POINT::default();
    unsafe {
        _ = GetCursorPos(&mut cursor);
        // Adopt the DPI of the target monitor before measuring.
        _ = SetWindowPos(hwnd, None, cursor.x, cursor.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    restyle(hwnd);
    fit(hwnd);
    unsafe {
        _ = ShowWindow(hwnd, SW_SHOW);
        _ = SetForegroundWindow(hwnd);
        SetTimer(Some(hwnd), TIMER_REVEAL, 15, None);
    }
    if stale == Some(true) {
        with(App::poll);
    }
}

fn close(hwnd: HWND) {
    unsafe {
        _ = KillTimer(Some(hwnd), TIMER_REVEAL);
        _ = ShowWindow(hwnd, SW_HIDE);
    }
    with(|a| {
        a.finish_rename(true);
        a.canvas = None;
        a.closed = Instant::now();
    });
}

/// Sizes the panel to its content, anchored to the bottom right of the work area.
fn fit(hwnd: HWND) {
    let Some((scale, height)) = with(|a| (a.scale(), a.content_height())) else { return };
    unsafe {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
        let area = info.rcWork;
        let margin = (MARGIN as f32 * scale) as i32;
        let w = (panel::WIDTH * scale).round() as i32;
        let h = ((height * scale).round() as i32).min(area.bottom - area.top - 2 * margin);
        let (x, y) = (area.right - w - margin, area.bottom - h - margin);
        _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
    }
    with(|a| {
        a.scroll = a.scroll.min(a.max_scroll());
        a.redraw();
    });
}

fn restyle(hwnd: HWND) {
    let Some((dark, glass)) = with(|a| (a.dark(), a.config.transparency)) else { return };
    unsafe fn set<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: T) {
        unsafe { _ = DwmSetWindowAttribute(hwnd, attribute, &value as *const T as _, size_of::<T>() as u32) };
    }
    unsafe {
        let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        _ = DwmExtendFrameIntoClientArea(hwnd, &m);
        set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, dark as i32);
        set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
        set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, if glass { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_NONE });
    }
}

fn act(hwnd: HWND, action: Action) {
    match action {
        Action::Refresh => {
            with(App::poll);
        }
        Action::OpenSettings | Action::Back => {
            with(|a| {
                a.view = if action == Action::Back { View::Devices } else { View::Settings };
                a.scroll = 0.0;
                a.hover = None;
                a.focus = None;
            });
            fit(hwnd);
        }
        Action::Device(id) => device_menu(hwnd, &id),
        Action::Set(setting) => {
            with(|a| a.set(setting));
            restyle(hwnd);
            fit(hwnd);
        }
    }
}

type Label = fn(&Text) -> &'static str;

const ICONS: [(Kind, Label); 7] = [
    (Kind::Mouse, |t| t.mouse),
    (Kind::Keyboard, |t| t.keyboard),
    (Kind::Headphones, |t| t.headphones),
    (Kind::Earbuds, |t| t.earbuds),
    (Kind::Gamepad, |t| t.gamepad),
    (Kind::Phone, |t| t.phone),
    (Kind::Other, |t| t.generic),
];

fn device_menu(hwnd: HWND, id: &str) {
    let Some((pinned, t)) = with(|a| (a.config.tray_device.as_deref() == Some(id), a.config.language.text())) else { return };
    let choice = unsafe {
        let (Ok(menu), Ok(icons)) = (CreatePopupMenu(), CreatePopupMenu()) else { return };
        for (i, (_, label)) in ICONS.iter().enumerate() {
            _ = AppendMenuW(icons, MF_STRING, 100 + i, &HSTRING::from(label(t)));
        }
        _ = AppendMenuW(menu, MF_STRING, 1, &HSTRING::from(t.rename));
        _ = AppendMenuW(menu, MF_POPUP, icons.0 as usize, &HSTRING::from(t.icon));
        _ = AppendMenuW(menu, if pinned { MF_STRING | MF_CHECKED } else { MF_STRING }, 2, &HSTRING::from(t.pin));
        _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        _ = AppendMenuW(menu, MF_STRING, 3, &HSTRING::from(t.move_up));
        _ = AppendMenuW(menu, MF_STRING, 4, &HSTRING::from(t.move_down));
        _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        _ = AppendMenuW(menu, MF_STRING, 5, &HSTRING::from(t.hide));
        track(hwnd, menu)
    };
    with(|a| {
        let shown = a.config.arrange(&a.store.devices);
        match choice {
            1 => {
                let name = shown.iter().find(|d| d.reading.id == id).map(|d| d.reading.name.clone());
                a.rename = Some((id.to_string(), name.unwrap_or_default()));
                a.redraw();
                return;
            }
            2 => a.config.tray_device = (!pinned).then(|| id.to_string()),
            3 => a.config.move_device(&shown, id, -1),
            4 => a.config.move_device(&shown, id, 1),
            5 => a.config.prefs(id).hidden = true,
            n if (100..100 + ICONS.len()).contains(&n) => a.config.prefs(id).icon = Some(ICONS[n - 100].0),
            _ => return,
        }
        a.changed();
    });
    if visible(hwnd) {
        fit(hwnd);
    }
}

fn tray_menu(hwnd: HWND) {
    let Some(t) = with(|a| a.config.language.text()) else { return };
    let choice = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        _ = AppendMenuW(menu, MF_STRING, 1, &HSTRING::from(t.open));
        _ = AppendMenuW(menu, MF_STRING, 2, &HSTRING::from(t.refresh));
        _ = AppendMenuW(menu, MF_STRING, 3, &HSTRING::from(t.settings));
        _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        _ = AppendMenuW(menu, MF_STRING, 4, &HSTRING::from(t.quit));
        // Without the foreground the menu would not close when clicking elsewhere.
        _ = SetForegroundWindow(hwnd);
        track(hwnd, menu)
    };
    match choice {
        1 => open(hwnd, View::Devices),
        2 => _ = with(App::poll),
        3 => open(hwnd, View::Settings),
        4 => unsafe { _ = DestroyWindow(hwnd) },
        _ => {}
    }
}

/// Shows a menu at the pointer and returns the chosen id, or 0. Destroys the menu.
unsafe fn track(hwnd: HWND, menu: HMENU) -> usize {
    unsafe {
        let mut p = POINT::default();
        _ = GetCursorPos(&mut p);
        if let Some(dark) = with(|a| a.dark()) {
            system::set_menu_theme(dark);
        }
        let choice = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, hwnd, None);
        _ = DestroyMenu(menu);
        choice.0 as usize
    }
}

fn key(hwnd: HWND, key: VIRTUAL_KEY) {
    let renaming = with(|a| a.rename.is_some()).unwrap_or(false);
    match key {
        VK_ESCAPE if renaming => _ = with(|a| a.finish_rename(false)),
        VK_RETURN if renaming => _ = with(|a| a.finish_rename(true)),
        _ if renaming => {}
        VK_ESCAPE => match with(|a| a.view) {
            Some(View::Settings) => act(hwnd, Action::Back),
            _ => close(hwnd),
        },
        VK_TAB => _ = with(|a| a.move_focus(unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0)),
        VK_DOWN => _ = with(|a| a.move_focus(false)),
        VK_UP => _ = with(|a| a.move_focus(true)),
        VK_RETURN | VK_SPACE => {
            if let Some(action) = with(|a| a.focus.clone()).flatten() {
                act(hwnd, action);
            }
        }
        _ => {}
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        tray::MESSAGE => match lparam.0 as u32 {
            WM_LBUTTONUP => {
                // Clicking the icon first deactivates the panel, which closes it.
                let just_closed = with(|a| a.closed.elapsed() < Duration::from_millis(250)) == Some(true);
                if visible(hwnd) {
                    close(hwnd);
                } else if !just_closed {
                    open(hwnd, View::Devices);
                }
            }
            WM_RBUTTONUP => tray_menu(hwnd),
            _ => {}
        },
        OPEN => open(hwnd, View::Devices),
        READINGS => {
            let readings = unsafe { Box::from_raw(lparam.0 as *mut Vec<Reading>) };
            with(|a| a.receive(*readings));
            if visible(hwnd) {
                fit(hwnd);
            }
        }
        WM_PAINT => {
            with(App::paint);
            unsafe { _ = ValidateRect(Some(hwnd), None) };
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            let (w, h) = point(lparam);
            with(|a| a.canvas.as_ref().map(|c| c.resize(w as u32, h as u32)));
        }
        WM_DPICHANGED => {
            with(|a| a.canvas = None);
        }
        WM_ACTIVATE if wparam.0 & 0xffff == 0 => {
            if visible(hwnd) {
                close(hwnd);
            }
        }
        WM_TIMER => match wparam.0 {
            TIMER_REVEAL => {
                if with(|a| {
                    a.redraw();
                    a.reveal() >= 1.0
                }) == Some(true)
                {
                    unsafe { _ = KillTimer(Some(hwnd), TIMER_REVEAL) };
                }
            }
            TIMER_REFRESH => {
                unsafe { _ = KillTimer(Some(hwnd), TIMER_REFRESH) };
                with(App::poll);
            }
            _ => {}
        },
        WM_DEVICECHANGE => {
            // Connecting one device fires many events; wait for them to settle.
            unsafe { SetTimer(Some(hwnd), TIMER_REFRESH, 2500, None) };
        }
        WM_POWERBROADCAST if wparam.0 as u32 == PBT_APMRESUMEAUTOMATIC => {
            unsafe { SetTimer(Some(hwnd), TIMER_REFRESH, 5000, None) };
        }
        WM_SETTINGCHANGE => {
            with(|a| {
                a.update_tray();
                a.redraw();
            });
        }
        WM_MOUSEMOVE => {
            with(|a| {
                let hit = a.hit(lparam);
                a.set_hover(hit);
            });
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe { _ = TrackMouseEvent(&mut track) };
        }
        WM_MOUSELEAVE => {
            with(|a| a.set_hover(None));
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let hit = with(|a| {
                a.finish_rename(true);
                a.hit(lparam)
            });
            if let Some(action) = hit.flatten()
                && (msg == WM_LBUTTONUP || matches!(action, Action::Device(_))) {
                    act(hwnd, action);
                }
        }
        WM_MOUSEWHEEL => {
            let delta = (wparam.0 >> 16) as u16 as i16 as f32 / 120.0;
            with(|a| {
                a.scroll = (a.scroll - delta * 48.0).clamp(0.0, a.max_scroll());
                a.redraw();
            });
        }
        WM_KEYDOWN => key(hwnd, VIRTUAL_KEY(wparam.0 as u16)),
        WM_CHAR => {
            with(|a| {
                if let Some((_, text)) = &mut a.rename {
                    match char::from_u32(wparam.0 as u32) {
                        Some('\u{8}') => _ = text.pop(),
                        Some(c) if !c.is_control() && text.chars().count() < 60 => text.push(c),
                        _ => {}
                    }
                    a.redraw();
                }
            });
        }
        WM_DESTROY => {
            with(|a| a.tray.remove());
            unsafe { PostQuitMessage(0) };
        }
        _ => {
            if with(|a| {
                let restarted = msg == a.taskbar_created;
                if restarted {
                    a.tray.invalidate();
                    a.update_tray();
                }
                restarted
            }) != Some(true)
            {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
        }
    }
    LRESULT(0)
}

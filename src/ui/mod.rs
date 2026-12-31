//! Windows, message loop and state. Drawing lives in `panel` and `cards`, the icon in `tray`.

mod canvas;
mod cards;
mod icons;
mod panel;
#[cfg(debug_assertions)]
mod render;
mod theme;
mod tray;

use crate::config::{Config, Theme, TrayStyle};
use crate::domain::{Device, HEAT_MINUTES, Heat, Kind, Reading, Store, now};
use crate::i18n::{Chip, Text};
use crate::monitor::{self, Command, Need, Snapshot};
use crate::screens::{self, Order, Screen};
use crate::shortcuts::Shortcut;
use crate::update::{self, Version};
use crate::{sensor, shortcuts, system};
use canvas::Canvas;
use cards::{Answer, Card, Pick, Subject};
use panel::{Action, Drawn, Module, Retry, Scene, Setting, Slider, View};
#[cfg(debug_assertions)]
pub use render::render;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use theme::Palette;
use tray::{Face, Look, Tray};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("VoltrayPanel");
const ALERT_CLASS: PCWSTR = w!("VoltrayAlert");
const READINGS: u32 = WM_APP + 2;
const OPEN: u32 = WM_APP + 3;
const SNAPSHOT: u32 = WM_APP + 4;
/// The sensor was set up or removed. The exit code comes in the message.
const SENSOR: u32 = WM_APP + 5;
const UPDATE: u32 = WM_APP + 6;
const SCREENS: u32 = WM_APP + 7;
/// Programs that can be added as shortcuts.
const APPS: u32 = WM_APP + 8;
/// The shortcut to add, or nothing when the person cancelled.
const CHOSEN: u32 = WM_APP + 9;
const TIMER_REVEAL: usize = 1;
const TIMER_REFRESH: usize = 2;
/// Alerts held back while a full-screen program runs.
const TIMER_RETRY: usize = 3;
const TIMER_DISMISS: usize = 4;
const REVEAL: f32 = 0.28;
const MARGIN: i32 = 12;
const HISTORY: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

enum Request {
    Poll,
    Interval(Duration),
}

struct App {
    hwnd: HWND,
    alert: HWND,
    config: Config,
    store: Store,
    tray: Tray,
    worker: Sender<Request>,
    monitor: Sender<Command>,
    taskbar_created: u32,
    polling: bool,
    last_poll: Option<Instant>,

    live: Snapshot,
    history: VecDeque<(Instant, [f32; 3])>,
    /// Processor and graphics.
    heat: [Heat; 2],
    /// Highest temperature over the limit.
    hot: Option<f32>,

    cards: Vec<Card>,
    card_hits: Vec<(canvas::Rect, Pick)>,
    card_hover: Option<Pick>,
    card_canvas: Option<Canvas>,

    shown: bool,
    view: View,
    canvas: Option<Canvas>,
    drawn: Drawn,
    hover: Option<Action>,
    focus: Option<Action>,
    drag: Option<Action>,
    rename: Option<(String, String)>,
    scroll: f32,
    opened: Instant,
    closed: Instant,
    /// Transparency is on and Windows supports it.
    glass: bool,
    autostart: bool,
    sensor: bool,
    sensor_busy: bool,
    update: Option<Version>,
    next_check: Instant,

    screens: Vec<Screen>,
    screen_orders: Sender<Order>,
    screens_read: Instant,
    /// Id of the monitor being explained.
    help: Option<String>,
    retry: Retry,
    /// Icons of `config.shortcuts`, while the panel is open.
    icons: Vec<Option<Vec<u8>>>,
    apps: Option<Vec<Shortcut>>,
    filter: String,
    /// A dialog to choose a file is open.
    browsing: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` with the state borrowed. Win32 calls that send messages back to this
/// window must stay outside of it: re-entrant calls find the state busy and are skipped.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

type WindowProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

unsafe fn window(class: PCWSTR, style: WINDOW_EX_STYLE, proc: WindowProc) -> Result<HWND> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let definition = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&definition);
        let style = style | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        CreateWindowExW(style, class, w!("Voltray"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)
    }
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
        let hwnd = window(CLASS, WINDOW_EX_STYLE::default(), wndproc)?;
        let alert = window(ALERT_CLASS, WS_EX_NOACTIVATE, alert_proc)?;

        let (worker, requests) = channel();
        let interval = minutes(config.refresh_minutes);
        let target = hwnd.0 as isize;
        std::thread::spawn(move || poll_loop(target, requests, interval, poll));
        let (monitor, commands) = channel();
        std::thread::spawn(move || monitor::run(commands, |snapshot| post(target, SNAPSHOT, snapshot)));

        let (screen_orders, orders) = channel();
        if !config.ephemeral {
            let kept = config.screen_levels.clone();
            std::thread::spawn(move || screens::run(orders, kept, |screens| post(target, SCREENS, screens)));
        }

        let start = Instant::now();
        let app = App {
            hwnd,
            alert,
            store: config.load_devices(),
            config,
            tray: Tray::new(hwnd),
            worker,
            monitor,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            polling: true,
            last_poll: None,
            live: Snapshot::default(),
            history: VecDeque::new(),
            heat: Default::default(),
            hot: None,
            cards: vec![],
            card_hits: vec![],
            card_hover: None,
            card_canvas: None,
            shown: false,
            view: View::Summary,
            canvas: None,
            drawn: Drawn::default(),
            hover: None,
            focus: None,
            drag: None,
            rename: None,
            scroll: 0.0,
            opened: start,
            closed: start,
            glass: false,
            autostart: false,
            sensor: false,
            sensor_busy: false,
            update: None,
            next_check: start,
            screens: vec![],
            screen_orders,
            screens_read: start,
            help: None,
            retry: Retry::Idle,
            icons: vec![],
            apps: None,
            filter: String::new(),
            browsing: false,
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
    Duration::from_secs(n.clamp(1, 15) as u64 * 60)
}

/// Hands a value to the window thread. False when the window is gone.
fn post<T>(hwnd: isize, message: u32, value: T) -> bool {
    let value = Box::into_raw(Box::new(value));
    unsafe {
        let sent = PostMessageW(Some(HWND(hwnd as _)), message, WPARAM(0), LPARAM(value as isize)).is_ok();
        if !sent {
            drop(Box::from_raw(value));
        }
        sent
    }
}

fn poll_loop(hwnd: isize, requests: Receiver<Request>, mut interval: Duration, poll: fn() -> Vec<Reading>) {
    while post(hwnd, READINGS, poll()) {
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

    fn palette(&self, transparent: bool) -> Palette {
        let dark = self.dark();
        Palette::new(dark, theme::accent(&self.config.accent, dark), transparent)
    }

    fn text(&self) -> &'static Text {
        self.config.language.text()
    }

    fn devices(&self) -> Vec<Device> {
        self.config.arrange(&self.store.devices)
    }

    fn poll(&mut self) {
        if !self.polling {
            self.polling = true;
            _ = self.worker.send(Request::Poll);
        }
        self.redraw();
    }

    /// Tells the monitor what is on screen, so nothing else is read.
    fn sync_need(&self) {
        let (on, view) = (self.config.summary, self.view);
        let summary = self.shown && view == View::Summary;
        let need = Need {
            live: self.shown,
            net: summary && on.network,
            // While hot, to name the culprit in the alert.
            processes: self.shown && view == View::System || self.hot.is_some(),
            disks: self.shown && view == View::System,
            audio: self.shown && view == View::Audio || summary && on.audio,
        };
        _ = self.monitor.send(Command::Need(need));
    }

    fn receive(&mut self, readings: Vec<Reading>) {
        self.polling = false;
        self.last_poll = Some(Instant::now());
        self.store.apply(readings, now());
        self.config.save_devices(&self.store);
        self.check_batteries();
        self.update_tray();
        self.check_updates();
    }

    /// Once a day. It runs after a poll, so it needs no timer of its own.
    fn check_updates(&mut self) {
        if !self.config.updates || self.config.ephemeral || Instant::now() < self.next_check {
            return;
        }
        // Sooner when it fails: right after signing in there may be no network yet.
        self.next_check = Instant::now() + HOUR;
        let target = self.hwnd.0 as isize;
        std::thread::spawn(move || update::latest().map(|version| post(target, UPDATE, version)));
    }

    fn updates_checked(&mut self, latest: Version) {
        if self.config.updates {
            self.next_check = Instant::now() + 24 * HOUR;
            self.update = Some(latest).filter(|v| *v > Version::current());
        }
    }

    /// Follows changes made with the buttons of the monitor.
    fn read_screens(&mut self) {
        if self.config.summary.brightness && self.screens_read.elapsed() > Duration::from_secs(30) {
            self.screens_read = Instant::now();
            _ = self.screen_orders.send(Order::Read);
        }
    }

    fn receive_screens(&mut self, mut screens: Vec<Screen>) {
        // A slider being dragged knows better.
        if self.drag.is_some() {
            return;
        }
        let mut levels = self.config.screen_levels.clone();
        for s in &screens {
            match s.level {
                Some(level) if s.unconfirmed => _ = levels.insert(s.id.clone(), level),
                Some(_) => _ = levels.remove(&s.id),
                None => {}
            }
        }
        if levels != self.config.screen_levels {
            self.config.screen_levels = levels;
            self.config.save();
        }
        screens.retain(|s| !self.config.hidden_screens.contains(&s.name));
        self.screens = screens;
        if self.view == View::ScreenHelp && self.retry == Retry::Asking {
            let silent = self.screens.iter().any(|s| Some(&s.id) == self.help.as_ref() && s.level.is_none());
            if silent {
                self.retry = Retry::Failed;
            } else {
                self.show(View::Summary);
            }
        }
    }

    fn hide_screen(&mut self) {
        if let Some(i) = self.screens.iter().position(|s| Some(&s.id) == self.help.as_ref()) {
            let name = self.screens[i].name.clone();
            self.screens.retain(|s| s.name != name);
            self.config.hidden_screens.push(name);
            self.changed();
        }
    }

    fn load_icons(&mut self) {
        self.icons = if self.shown { self.config.shortcuts.iter().map(Shortcut::pixels).collect() } else { vec![] };
    }

    fn shortcuts_changed(&mut self) {
        self.load_icons();
        self.focus = None;
        self.hover = None;
        self.changed();
    }

    fn remove_shortcut(&mut self, path: &str) {
        self.config.shortcuts.retain(|s| {
            if s.path == path {
                s.delete_icon();
            }
            s.path != path
        });
    }

    fn check_batteries(&mut self) {
        if self.config.alert_at == 0 {
            return;
        }
        let t = self.text();
        let alerts = self.store.take_alerts(self.config.alert_at, now());
        // `arrange` applies custom names and drops hidden devices.
        for d in self.config.arrange(&alerts) {
            let r = &d.reading;
            let detail = d
                .minutes_left()
                .map_or(t.alert_battery_plain.to_string(), |m| (t.alert_battery_left)(&panel::duration(t, m)));
            let title = (t.alert_battery)(&r.name, r.level);
            self.push_card(Card { subject: Subject::Device(r.id.clone()), icon: icons::device(r.kind), title, detail });
        }
    }

    fn push_card(&mut self, card: Card) {
        self.cards.retain(|c| c.subject != card.subject);
        self.cards.push(card);
    }

    fn observe(&mut self, snapshot: Snapshot) {
        let load = &snapshot.load;
        let temperatures =
            [(Chip::Cpu, load.cpu_temperature), (Chip::Gpu, load.gpu.as_ref().and_then(|g| g.temperature))];
        let ram = load.ram_used as f32 * 100.0 / load.ram_total.max(1) as f32;
        // The first processor sample has nothing to compare with and reads 0.
        if !self.history.is_empty() || load.cpu > 0.0 {
            self.history.push_back((Instant::now(), [load.cpu, load.gpu.as_ref().map_or(0.0, |g| g.load), ram]));
        }
        // One point older than the window, so the line starts at its edge.
        while self.history.get(1).is_some_and(|(at, _)| at.elapsed() > HISTORY) {
            self.history.pop_front();
        }

        // Sections that were not requested come empty; keep their last value so that
        // switching tabs does not flash.
        let audio = if self.drag.is_some() { None } else { snapshot.audio };
        self.live = Snapshot {
            load: snapshot.load,
            net: snapshot.net.or(self.live.net.take()),
            processes: if snapshot.processes.is_empty() { std::mem::take(&mut self.live.processes) } else { snapshot.processes },
            disks: if snapshot.disks.is_empty() { std::mem::take(&mut self.live.disks) } else { snapshot.disks },
            audio: audio.or(self.live.audio.take()),
        };
        self.check_heat(temperatures);
        if self.shown {
            self.redraw();
        }
    }

    fn check_heat(&mut self, temperatures: [(Chip, Option<f32>); 2]) {
        let limit = self.config.heat_at;
        let known = temperatures.into_iter().filter_map(|(chip, t)| Some((chip, t?))).filter(|_| limit > 0);
        let mut hot = None;
        for (chip, degrees) in known {
            if degrees >= limit as f32 {
                hot = Some(degrees.max(hot.unwrap_or(0.0)));
            }
            if !self.heat[chip as usize].observe(degrees, limit, now()) {
                continue;
            }
            let t = self.text();
            let detail = self
                .live
                .processes
                .first()
                .map_or(t.alert_heat_plain.to_string(), |p| (t.alert_heat_process)(&p.name));
            let title = (t.alert_heat)(chip, HEAT_MINUTES, degrees.round() as u32);
            self.push_card(Card { subject: Subject::Heat(chip), icon: icons::HEAT, title, detail });
        }
        let before = std::mem::replace(&mut self.hot, hot);
        if before.is_some() != hot.is_some() {
            self.sync_need();
        }
        if before != hot {
            self.update_tray();
        }
    }

    fn update_tray(&mut self) {
        let devices = self.devices();
        let dark = system::taskbar_is_dark();
        let ink = if dark { 0xf2f4f6 } else { 0x1b1f24 };
        let shown = self.config.tray_pick(&devices);
        let lowest = devices.iter().filter(|d| d.online && !d.reading.charging).min_by_key(|d| d.reading.level);
        let low = lowest.filter(|d| d.reading.level <= self.config.alert_at);
        let style = |d: &Device| match self.config.tray_style {
            TrayStyle::Ring => Face::Ring(d.reading.level),
            TrayStyle::Number => Face::Text(d.reading.level.to_string()),
            TrayStyle::Battery => Face::Battery(d.reading.level),
            TrayStyle::Logo => Face::Logo { dark },
        };
        let accent = theme::accent(&self.config.accent, dark);
        // The most urgent fact wins.
        let (face, fill) = if let Some(t) = self.hot {
            (Face::Text(format!("{t:.0}°")), theme::warn(dark))
        } else if let Some(d) = low {
            // The logo has no level, so a low battery shows as a ring.
            let face = if self.config.tray_style == TrayStyle::Logo { Face::Ring(d.reading.level) } else { style(d) };
            (face, theme::warn(dark))
        } else if devices.iter().any(|d| d.online && d.reading.charging) {
            (Face::Bolt, theme::charge(dark))
        } else if let Some(d) = shown {
            (style(d), if self.config.tray_style == TrayStyle::Number { ink } else { accent })
        } else {
            (Face::Logo { dark }, ink)
        };
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
        let lines: Vec<String> = devices
            .iter()
            .filter(|d| d.online)
            .map(|d| format!("{}: {}%", d.reading.name, d.reading.level))
            .collect();
        let tip = if lines.is_empty() { "Voltray".into() } else { lines.join("\n") };
        self.tray.update(Look { face, fill, ink, size }, tip);
    }

    fn redraw(&self) {
        unsafe { _ = InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn desired_height(&self) -> f32 {
        match self.view {
            View::Summary => panel::summary_height(&self.config, &self.devices(), self.update.is_some(), &self.screens),
            _ => panel::TALL,
        }
    }

    fn visible_height(&self) -> f32 {
        client(self.hwnd).1 as f32 / scale(self.hwnd)
    }

    fn scroll_by(&mut self, delta: f32) {
        let max = (self.drawn.content - self.visible_height()).max(0.0);
        self.scroll = (self.scroll + delta).clamp(0.0, max);
        self.redraw();
    }

    fn reveal(&self) -> f32 {
        let t = (self.opened.elapsed().as_secs_f32() / REVEAL).min(1.0);
        1.0 - (1.0 - t).powi(3)
    }

    fn show(&mut self, view: View) {
        self.view = view;
        self.scroll = 0.0;
        self.hover = None;
        self.focus = None;
        self.rename = None;
        self.filter.clear();
        if view != View::Pick {
            self.apps = None;
        }
        self.sync_need();
    }

    fn paint(&mut self) {
        let (w, h) = client(self.hwnd);
        if w == 0 || h == 0 {
            return;
        }
        let scale = scale(self.hwnd);
        if self.canvas.is_none() {
            self.canvas = Canvas::new(self.hwnd, w as u32, h as u32, scale * 96.0).ok();
        }
        let Some(canvas) = &self.canvas else { return };
        let devices = self.devices();
        let history: Vec<panel::Sample> = self
            .history
            .iter()
            .map(|(at, v)| ((1.0 - at.elapsed().as_secs_f32() / HISTORY.as_secs_f32()).max(0.0), *v))
            .collect();
        let scene = Scene {
            view: self.view,
            config: &self.config,
            text: self.text(),
            palette: self.palette(self.glass),
            devices: &devices,
            live: &self.live,
            screens: &self.screens,
            help: self.screens.iter().find(|s| Some(&s.id) == self.help.as_ref()).map(|s| (s, self.retry)),
            icons: &self.icons,
            apps: self.apps.as_deref(),
            filter: &self.filter,
            history: &history,
            hover: self.hover.clone(),
            focus: self.focus.clone(),
            rename: self.rename.as_ref().map(|(id, text)| (id.as_str(), text.as_str())),
            polling: self.polling,
            minutes_since_poll: self.last_poll.map(|t| t.elapsed().as_secs() / 60),
            autostart: self.autostart,
            sensor: self.sensor,
            update: self.update,
            reveal: self.reveal(),
            scroll: self.scroll,
            height: h as f32 / scale,
            now: now(),
        };
        self.drawn = scene.draw(canvas);
        if canvas.end().is_err() {
            self.canvas = None;
            self.redraw();
        }
    }

    fn paint_cards(&mut self) {
        let (w, h) = client(self.alert);
        if w == 0 || h == 0 || self.cards.is_empty() {
            return;
        }
        if self.card_canvas.is_none() {
            self.card_canvas = Canvas::new(self.alert, w as u32, h as u32, scale(self.alert) * 96.0).ok();
        }
        let Some(canvas) = &self.card_canvas else { return };
        self.card_hits = cards::draw(canvas, &self.cards, &self.palette(false), self.text(), self.card_hover);
        if canvas.end().is_err() {
            self.card_canvas = None;
        }
    }

    fn card_at(&self, lparam: LPARAM) -> Option<Pick> {
        let (x, y) = dips(self.alert, lparam);
        self.card_hits.iter().find(|(r, _)| r.contains(x, y)).map(|(_, pick)| *pick)
    }

    /// Applies the answer to a card and returns the view to open, if any.
    fn answer(&mut self, (index, answer): Pick) -> Option<View> {
        if index >= self.cards.len() {
            return None;
        }
        let subject = self.cards.remove(index).subject;
        self.card_hover = None;
        let until = match answer {
            Answer::Open if matches!(subject, Subject::Heat(_)) => return Some(View::System),
            Answer::SeeSystem => return Some(View::System),
            Answer::Open => return Some(View::Devices),
            Answer::Remind => now() + 3600,
            Answer::MuteToday => system::next_midnight(now()),
        };
        match subject {
            Subject::Device(id) => {
                self.store.snooze(&id, until);
                self.config.save_devices(&self.store);
            }
            Subject::Heat(chip) => self.heat[chip as usize].muted_until = until,
        }
        None
    }

    fn hit(&self, lparam: LPARAM) -> Option<Action> {
        let (x, y) = dips(self.hwnd, lparam);
        self.drawn.at(x, y).map(|h| h.action.clone())
    }

    fn set_hover(&mut self, action: Option<Action>) {
        if self.hover != action {
            self.hover = action;
            self.redraw();
        }
    }

    fn move_focus(&mut self, back: bool) {
        let hits = &self.drawn.hits;
        let n = hits.len();
        if n == 0 {
            return;
        }
        let at = self.focus.as_ref().and_then(|f| hits.iter().position(|h| h.action == *f));
        let next = match (at, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.focus = Some(hits[next].action.clone());
        self.scroll_by(self.drawn.scroll_to(next, self.visible_height()));
    }

    /// Moves the slider being dragged to a pointer position.
    fn drag_to(&mut self, x: f32) {
        let Some(action) = self.drag.clone() else { return };
        if let Some(hit) = self.drawn.hits.iter().find(|h| h.action == action)
            && let Action::Slide(slider) = action
        {
            self.slide(slider, hit.slide(x));
        }
    }

    fn slider_value(&mut self, slider: &Slider) -> Option<&mut u8> {
        match slider {
            Slider::Volume => self.live.audio.as_mut().map(|a| &mut a.volume),
            Slider::Brightness(id) => self.screens.iter_mut().find(|s| s.id == *id).and_then(|s| s.level.as_mut()),
            Slider::App(key) => self.live.audio.as_mut()?.apps.iter_mut().find(|a| a.key == *key).map(|a| &mut a.volume),
        }
    }

    fn slide(&mut self, slider: Slider, value: u8) {
        // Shown at once; the monitor confirms it with its next sample.
        match self.slider_value(&slider) {
            Some(current) if *current != value => *current = value,
            _ => return,
        }
        match slider {
            Slider::Volume => _ = self.monitor.send(Command::Volume(value)),
            Slider::App(key) => _ = self.monitor.send(Command::AppVolume(key, value)),
            Slider::Brightness(id) => _ = self.screen_orders.send(Order::Set(id, value)),
        }
        self.redraw();
    }

    /// Arrow keys on a focused slider. False when the focus is elsewhere.
    fn nudge(&mut self, delta: i32) -> bool {
        let Some(Action::Slide(slider)) = self.focus.clone() else { return false };
        if let Some(value) = self.slider_value(&slider).map(|v| *v) {
            self.slide(slider, (value as i32 + delta).clamp(0, 100) as u8);
        }
        true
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
            Setting::Module(module, v) => match module {
                Module::Batteries => c.summary.batteries = v,
                Module::Performance => c.summary.performance = v,
                Module::Network => c.summary.network = v,
                Module::Audio => c.summary.audio = v,
                Module::Brightness => {
                    c.summary.brightness = v;
                    // Turning it on again brings back the monitors that were left out.
                    c.hidden_screens.clear();
                    _ = self.screen_orders.send(Order::Read);
                }
                Module::Shortcuts => c.summary.shortcuts = v,
            },
            Setting::AlertAt(v) => c.alert_at = v,
            Setting::HeatAt(v) => c.heat_at = v,
            Setting::Theme(v) => c.theme = v,
            Setting::Accent(v) => c.accent = v.into(),
            Setting::Layout(v) => c.layout = v,
            Setting::Compact(v) => c.compact = v,
            Setting::Transparency(v) => c.transparency = v,
            Setting::TrayStyle(v) => c.tray_style = v,
            Setting::RefreshMinutes(v) => {
                c.refresh_minutes = v;
                _ = self.worker.send(Request::Interval(minutes(v)));
            }
            Setting::Language(v) => c.language = v,
            Setting::ShowOffline(v) => c.show_offline = v,
            Setting::Autostart(v) => {
                system::set_autostart(v);
                self.autostart = system::autostart();
            }
            Setting::Updates(v) => {
                c.updates = v;
                self.update = None;
                self.next_check = Instant::now();
                self.check_updates();
            }
            // Handled by `ask_sensor`: it needs a dialog and elevation.
            Setting::CpuTemperature(_) => {}
            Setting::UnhideAll => c.devices.values_mut().for_each(|p| p.hidden = false),
        }
        // A toggle under the pointer now carries the opposite action.
        self.hover = None;
        self.focus = None;
        self.changed();
    }
}

fn point(lparam: LPARAM) -> (i32, i32) {
    ((lparam.0 & 0xffff) as i16 as i32, (lparam.0 >> 16 & 0xffff) as i16 as i32)
}

fn scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) as f32 / 96.0 }
}

fn dips(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    let ((x, y), s) = (point(lparam), scale(hwnd));
    (x as f32 / s, y as f32 / s)
}

fn client(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    unsafe { _ = GetClientRect(hwnd, &mut r) };
    (r.right, r.bottom)
}

fn visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

fn timer(hwnd: HWND, id: usize, milliseconds: u32) {
    unsafe { _ = SetTimer(Some(hwnd), id, milliseconds, None) };
}

fn stop_timer(hwnd: HWND, id: usize) {
    unsafe { _ = KillTimer(Some(hwnd), id) };
}

fn open(hwnd: HWND, view: View) {
    let stale = with(|a| {
        a.shown = true;
        a.show(view);
        a.opened = Instant::now();
        a.autostart = system::autostart();
        a.sensor = sensor::installed();
        a.load_icons();
        a.read_screens();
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
    }
    timer(hwnd, TIMER_REVEAL, 15);
    if stale == Some(true) {
        with(App::poll);
    }
}

fn close(hwnd: HWND) {
    stop_timer(hwnd, TIMER_REVEAL);
    unsafe { _ = ShowWindow(hwnd, SW_HIDE) };
    with(|a| {
        a.finish_rename(true);
        a.canvas = None;
        a.drag = None;
        a.shown = false;
        a.icons = vec![];
        a.apps = None;
        a.closed = Instant::now();
        a.sync_need();
    });
}

/// Places a window at the bottom right of its monitor, no taller than the work area.
fn place(hwnd: HWND, height: f32) {
    let scale = scale(hwnd);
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
}

fn fit(hwnd: HWND) {
    if let Some(height) = with(|a| a.desired_height()) {
        place(hwnd, height);
        with(|a| a.redraw());
    }
}

unsafe fn attribute<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: T) -> bool {
    unsafe { DwmSetWindowAttribute(hwnd, attribute, &value as *const T as _, size_of::<T>() as u32) }.is_ok()
}

fn restyle(hwnd: HWND) {
    let Some((dark, glass)) = with(|a| (a.dark(), a.config.transparency)) else { return };
    unsafe {
        let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        _ = DwmExtendFrameIntoClientArea(hwnd, &m);
        attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, dark as i32);
        attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
        // Windows 10 has no backdrop; without it a translucent panel would be hard to read.
        let blurred = attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, if glass { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_NONE });
        with(|a| a.glass = glass && blurred);
    }
}

/// Shows, resizes or hides the alert window to match the pending cards.
fn show_cards() {
    let Some((hwnd, alert, height)) = with(|a| (a.hwnd, a.alert, cards::height(&a.cards))) else { return };
    if height == 0.0 {
        stop_timer(alert, TIMER_DISMISS);
        unsafe { _ = ShowWindow(alert, SW_HIDE) };
        with(|a| a.card_canvas = None);
        return;
    }
    // Never cover a game, a film or a presentation; try again until it ends.
    let state = unsafe { SHQueryUserNotificationState() };
    if matches!(state, Ok(QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE | QUNS_NOT_PRESENT)) {
        return timer(hwnd, TIMER_RETRY, 30_000);
    }
    with(|a| a.card_canvas = None);
    place(alert, height);
    unsafe {
        attribute(alert, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
        _ = ShowWindow(alert, SW_SHOWNOACTIVATE);
        _ = InvalidateRect(Some(alert), None, false);
    }
    timer(alert, TIMER_DISMISS, 20_000);
}

fn act(hwnd: HWND, action: Action) {
    match action {
        Action::Refresh => _ = with(App::poll),
        Action::Show(view) => {
            with(|a| a.show(view));
            fit(hwnd);
        }
        Action::Device(id) => device_menu(hwnd, &id),
        Action::Set(Setting::CpuTemperature(enable)) => ask_sensor(hwnd, enable),
        Action::Set(setting) => {
            with(|a| a.set(setting));
            restyle(hwnd);
            fit(hwnd);
        }
        // Moved by dragging or with the arrow keys.
        Action::Slide(_) => {}
        Action::Output(id) => _ = with(|a| a.monitor.send(Command::Output(id))),
        Action::MuteMicrophone(mute) => _ = with(|a| a.monitor.send(Command::MuteMicrophone(mute))),
        Action::Update => update::open_page(),
        Action::Shortcut(path) => {
            shortcuts::open(&path);
            close(hwnd);
        }
        Action::ScreenHelp(id) => {
            with(|a| {
                a.help = Some(id);
                a.retry = Retry::Idle;
                a.show(View::ScreenHelp);
            });
            fit(hwnd);
        }
        Action::RetryScreens => {
            with(|a| {
                a.retry = Retry::Asking;
                _ = a.screen_orders.send(Order::Read);
                a.redraw();
            });
        }
        Action::HideScreen => {
            with(App::hide_screen);
            act(hwnd, Action::Show(View::Summary));
        }
        Action::AddShortcut => {
            with(|a| a.show(View::Pick));
            fit(hwnd);
            later(hwnd, APPS, shortcuts::installed);
        }
        Action::Add(app) => {
            act(hwnd, Action::Show(View::Summary));
            later(hwnd, CHOSEN, move || Some(shortcuts::with_icon(app)));
        }
        Action::Browse(folder) => browse(hwnd, folder),
    }
}

/// Explains the driver, then changes it from another thread while Windows asks for permission.
fn ask_sensor(hwnd: HWND, enable: bool) {
    let Some((t, false)) = with(|a| (a.text(), a.sensor_busy)) else { return };
    let message = HSTRING::from(if enable { t.sensor_enable } else { t.sensor_remove });
    let title = HSTRING::from(t.cpu_temperature);
    let icon = if enable { MB_ICONWARNING } else { MB_ICONINFORMATION };
    if unsafe { MessageBoxW(Some(hwnd), &message, &title, MB_OKCANCEL | icon) } != IDOK {
        return;
    }
    with(|a| a.sensor_busy = true);
    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        let code = sensor::setup(enable);
        let (code, asked) = (code.unwrap_or(0), code.is_some());
        unsafe { _ = PostMessageW(Some(HWND(target as _)), SENSOR, WPARAM(code as usize), LPARAM(asked as isize)) };
    });
}

/// `accepted` is false when the person declined the permission.
fn sensor_changed(hwnd: HWND, code: u32, accepted: bool) {
    let t = with(|a| {
        a.sensor_busy = false;
        a.sensor = sensor::installed();
        a.text()
    });
    if !accepted {
        return;
    }
    if let (Some(t), true) = (t, code != 0) {
        let (message, title) = (HSTRING::from((t.sensor_failed)(code)), HSTRING::from(t.cpu_temperature));
        unsafe { MessageBoxW(Some(hwnd), &message, &title, MB_OK | MB_ICONERROR) };
    } else {
        open(hwnd, View::System);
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
    let Some((pinned, t)) = with(|a| (a.config.tray_device.as_deref() == Some(id), a.text())) else { return };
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
        let shown = a.devices();
        match choice {
            1 => {
                // Names are edited on the devices tab, where they have room.
                if a.view != View::Devices {
                    a.show(View::Devices);
                }
                let name = shown.iter().find(|d| d.reading.id == id).map(|d| d.reading.name.clone());
                a.rename = Some((id.to_string(), name.unwrap_or_default()));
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

/// Runs something slow away from the window and hands back its result.
fn later<T: Send + 'static>(hwnd: HWND, message: u32, work: impl FnOnce() -> T + Send + 'static) {
    let target = hwnd.0 as isize;
    std::thread::spawn(move || post(target, message, work()));
}

fn browse(hwnd: HWND, folder: bool) {
    if with(|a| std::mem::replace(&mut a.browsing, true)) == Some(false) {
        later(hwnd, CHOSEN, move || shortcuts::browse(folder).map(shortcuts::with_icon));
    }
}

fn shortcut_menu(hwnd: HWND, path: &str) {
    let Some(t) = with(|a| a.text()) else { return };
    let choice = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        _ = AppendMenuW(menu, MF_STRING, 1, &HSTRING::from(t.open));
        _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        _ = AppendMenuW(menu, MF_STRING, 2, &HSTRING::from(t.move_left));
        _ = AppendMenuW(menu, MF_STRING, 3, &HSTRING::from(t.move_right));
        _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        _ = AppendMenuW(menu, MF_STRING, 4, &HSTRING::from(t.remove));
        track(hwnd, menu)
    };
    match choice {
        1 => return act(hwnd, Action::Shortcut(path.into())),
        2 | 3 => _ = with(|a| a.config.move_shortcut(path, if choice == 2 { -1 } else { 1 })),
        4 => _ = with(|a| a.remove_shortcut(path)),
        _ => return,
    }
    with(App::shortcuts_changed);
    fit(hwnd);
}

fn tray_menu(hwnd: HWND) {
    let Some(t) = with(|a| a.text()) else { return };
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
        1 => open(hwnd, View::Summary),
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
            Some(View::Settings | View::Pick | View::ScreenHelp) => act(hwnd, Action::Show(View::Summary)),
            _ => close(hwnd),
        },
        VK_TAB => _ = with(|a| a.move_focus(unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0)),
        VK_LEFT if with(|a| a.nudge(-5)) == Some(true) => {}
        VK_RIGHT if with(|a| a.nudge(5)) == Some(true) => {}
        VK_DOWN | VK_RIGHT => _ = with(|a| a.move_focus(false)),
        VK_UP | VK_LEFT => _ = with(|a| a.move_focus(true)),
        // Part of what is being searched.
        VK_SPACE if with(|a| a.view) == Some(View::Pick) => {}
        VK_RETURN if with(|a| a.view == View::Pick && a.focus.is_none()) == Some(true) => {
            let first = with(|a| {
                let app = shortcuts::matching(a.apps.as_deref()?, &a.filter).first().copied().cloned();
                app.filter(|_| !a.filter.trim().is_empty())
            });
            if let Some(app) = first.flatten() {
                act(hwnd, Action::Add(app));
            }
        }
        VK_DELETE => {
            if let Some(Some(Action::Shortcut(path))) = with(|a| a.focus.clone()) {
                with(|a| {
                    a.remove_shortcut(&path);
                    a.shortcuts_changed();
                });
                fit(hwnd);
            }
        }
        VK_RETURN | VK_SPACE => {
            if let Some(action) = with(|a| a.focus.clone()).flatten() {
                act(hwnd, action);
            }
        }
        _ => {}
    }
}

fn watch_leave(hwnd: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe { _ = TrackMouseEvent(&mut track) };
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
                    open(hwnd, View::Summary);
                }
            }
            WM_RBUTTONUP => tray_menu(hwnd),
            _ => {}
        },
        OPEN => open(hwnd, View::Summary),
        READINGS => {
            let readings = unsafe { Box::from_raw(lparam.0 as *mut Vec<Reading>) };
            with(|a| a.receive(*readings));
            if visible(hwnd) {
                fit(hwnd);
            }
            show_pending();
        }
        UPDATE => {
            let latest = unsafe { Box::from_raw(lparam.0 as *mut Version) };
            with(|a| a.updates_checked(*latest));
            if visible(hwnd) {
                fit(hwnd);
            }
        }
        SCREENS => {
            let screens = unsafe { Box::from_raw(lparam.0 as *mut Vec<Screen>) };
            with(|a| a.receive_screens(*screens));
            if visible(hwnd) {
                fit(hwnd);
            }
        }
        APPS => {
            let apps = unsafe { Box::from_raw(lparam.0 as *mut Vec<Shortcut>) };
            with(|a| {
                a.apps = (a.view == View::Pick && a.shown).then_some(*apps);
                a.redraw();
            });
        }
        CHOSEN => {
            let chosen = unsafe { Box::from_raw(lparam.0 as *mut Option<Shortcut>) };
            let browsed = with(|a| std::mem::take(&mut a.browsing)) == Some(true);
            if let Some(shortcut) = *chosen {
                with(|a| {
                    a.config.add_shortcut(shortcut);
                    a.shortcuts_changed();
                });
            }
            // The dialog closed the panel.
            if browsed && !visible(hwnd) {
                open(hwnd, View::Summary);
            } else if visible(hwnd) {
                fit(hwnd);
            }
        }
        WM_DISPLAYCHANGE => _ = with(|a| a.screen_orders.send(Order::Read)),
        SENSOR => sensor_changed(hwnd, wparam.0 as u32, lparam.0 != 0),
        SNAPSHOT => {
            let snapshot = unsafe { Box::from_raw(lparam.0 as *mut Snapshot) };
            let before = with(|a| a.cards.len());
            with(|a| a.observe(*snapshot));
            if with(|a| a.cards.len()) > before {
                show_cards();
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
        WM_DPICHANGED => _ = with(|a| a.canvas = None),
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
                    stop_timer(hwnd, TIMER_REVEAL);
                }
            }
            TIMER_REFRESH => {
                stop_timer(hwnd, TIMER_REFRESH);
                with(App::poll);
            }
            TIMER_RETRY => {
                stop_timer(hwnd, TIMER_RETRY);
                show_cards();
            }
            _ => {}
        },
        // Connecting one device fires many events; wait for them to settle.
        WM_DEVICECHANGE => timer(hwnd, TIMER_REFRESH, 2500),
        WM_POWERBROADCAST if wparam.0 as u32 == PBT_APMRESUMEAUTOMATIC => timer(hwnd, TIMER_REFRESH, 5000),
        WM_SETTINGCHANGE => {
            with(|a| {
                a.update_tray();
                a.redraw();
            });
        }
        WM_MOUSEMOVE => {
            with(|a| {
                if a.drag.is_some() {
                    a.drag_to(dips(hwnd, lparam).0);
                } else {
                    let hit = a.hit(lparam);
                    a.set_hover(hit);
                }
            });
            watch_leave(hwnd);
        }
        WM_MOUSELEAVE => _ = with(|a| a.set_hover(None)),
        WM_LBUTTONDOWN => {
            let dragging = with(|a| {
                a.focus = None;
                a.drag = a.hit(lparam).filter(|h| matches!(h, Action::Slide(_)));
                a.drag_to(dips(hwnd, lparam).0);
                a.drag.is_some()
            });
            if dragging == Some(true) {
                unsafe { SetCapture(hwnd) };
            }
        }
        WM_CAPTURECHANGED => _ = with(|a| a.drag = None),
        WM_LBUTTONUP | WM_RBUTTONUP => {
            if with(|a| a.drag.is_some()) == Some(true) {
                unsafe { _ = ReleaseCapture() };
                return LRESULT(0);
            }
            let hit = with(|a| {
                a.finish_rename(true);
                a.hit(lparam)
            });
            match hit.flatten() {
                Some(Action::Shortcut(path)) if msg == WM_RBUTTONUP => shortcut_menu(hwnd, &path),
                Some(action) if msg == WM_LBUTTONUP || matches!(action, Action::Device(_)) => act(hwnd, action),
                _ => {}
            }
        }
        WM_MOUSEWHEEL => {
            let notches = (wparam.0 >> 16) as u16 as i16 as f32 / 120.0;
            with(|a| a.scroll_by(-notches * 56.0));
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
                } else if a.view == View::Pick {
                    match char::from_u32(wparam.0 as u32) {
                        Some('\u{8}') => _ = a.filter.pop(),
                        Some(c) if !c.is_control() && a.filter.chars().count() < 40 => a.filter.push(c),
                        _ => return,
                    }
                    a.focus = None;
                    a.scroll = 0.0;
                    a.redraw();
                }
            });
        }
        WM_DESTROY => {
            with(|a| a.tray.remove());
            unsafe { PostQuitMessage(0) };
        }
        _ => {
            let restarted = with(|a| {
                let restarted = msg == a.taskbar_created;
                if restarted {
                    a.tray.invalidate();
                    a.update_tray();
                }
                restarted
            });
            if restarted != Some(true) {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
        }
    }
    LRESULT(0)
}

fn show_pending() {
    if with(|a| !a.cards.is_empty()) == Some(true) {
        show_cards();
    }
}

extern "system" fn alert_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            with(App::paint_cards);
            unsafe { _ = ValidateRect(Some(hwnd), None) };
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            // Do not disappear while being read.
            stop_timer(hwnd, TIMER_DISMISS);
            let changed = with(|a| {
                let hover = a.card_at(lparam);
                std::mem::replace(&mut a.card_hover, hover) != hover
            });
            if changed == Some(true) {
                unsafe { _ = InvalidateRect(Some(hwnd), None, false) };
            }
            watch_leave(hwnd);
        }
        WM_MOUSELEAVE => {
            with(|a| a.card_hover = None);
            unsafe { _ = InvalidateRect(Some(hwnd), None, false) };
            timer(hwnd, TIMER_DISMISS, 8_000);
        }
        WM_LBUTTONUP => {
            let view = with(|a| a.card_at(lparam).and_then(|pick| a.answer(pick))).flatten();
            show_cards();
            if let (Some(view), Some(panel)) = (view, with(|a| a.hwnd)) {
                open(panel, view);
            }
        }
        WM_TIMER if wparam.0 == TIMER_DISMISS => {
            with(|a| a.cards.clear());
            show_cards();
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

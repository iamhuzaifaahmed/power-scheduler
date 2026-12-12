//! The main window: pick what and when, and manage the schedules.

use std::cell::RefCell;
use std::ptr::{null, null_mut};

use chrono::{Datelike, NaiveDateTime, NaiveTime, TimeDelta, Timelike};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::power::Action;
use crate::schedule::{now, Repeat, Schedule, Store, DAY_NAMES};
use crate::win::{self, Canvas, Font, CENTER, LEFT, RIGHT};

const CLASS: &str = "PSMain";
const WIDTH: i32 = 440;
const HEIGHT: i32 = 610;
const PAD: i32 = 16;
const INNER: i32 = WIDTH - PAD * 2;
const ROWS: usize = 4;
const WM_MOUSELEAVE: u32 = 0x02A3;
const PRESETS: [(u32, &str); 5] = [(15, "15 min"), (30, "30 min"), (60, "1 hour"), (120, "2 hours"), (180, "3 hours")];

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Timer,
    Once,
    Daily,
    Weekly,
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Delay,
    Hour,
    Minute,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Action(Action),
    Mode(Mode),
    Preset(u32),
    Field(Field),
    Step(Field, i32),
    Pm(bool),
    Day(u8),
    Force,
    Submit,
    CancelEdit,
    Edit(u32),
    Toggle(u32),
    Delete(u32),
}

struct State {
    store: Store,
    action: Action,
    mode: Mode,
    delay: u32,
    /// 1..=12
    hour: u32,
    minute: u32,
    pm: bool,
    days: u8,
    force: bool,
    editing: Option<u32>,
    /// Field that takes typed digits; `typed` = digits already entered.
    focus: Option<Field>,
    typed: bool,
    hover: Option<Hit>,
    hits: Vec<(RECT, Hit)>,
    scroll: usize,
    /// Result of the last action: (is error, text).
    message: Option<(bool, String)>,
}

impl State {
    fn new() -> Self {
        let mut store = Store::load();
        store.prune();
        store.repair_tasks();
        State {
            store,
            action: Action::Shutdown,
            mode: Mode::Timer,
            delay: 30,
            hour: 11,
            minute: 0,
            pm: true,
            days: 1 << now().weekday().num_days_from_sunday(),
            force: false,
            editing: None,
            focus: None,
            typed: false,
            hover: None,
            hits: Vec::new(),
            scroll: 0,
            message: None,
        }
    }

    fn time(&self) -> NaiveTime {
        let hour = self.hour % 12 + if self.pm { 12 } else { 0 };
        NaiveTime::from_hms_opt(hour, self.minute, 0).unwrap_or_default()
    }

    fn repeat(&self) -> Result<Repeat, String> {
        let time = self.time();
        Ok(match self.mode {
            Mode::Timer => Repeat::Once { at: now() + TimeDelta::minutes(i64::from(self.delay)) },
            Mode::Once => Repeat::Once {
                at: Repeat::Daily { time }.next_run(now()).ok_or("No next time")?,
            },
            Mode::Daily => Repeat::Daily { time },
            Mode::Weekly if self.days == 0 => return Err("Pick at least one day.".into()),
            Mode::Weekly => Repeat::Weekly { time, days: self.days },
        })
    }

    fn step(&mut self, field: Field, by: i32) {
        let wrap = |v: u32, by: i32, low: u32, count: i32| ((v - low) as i32 + by).rem_euclid(count) as u32 + low;
        match field {
            Field::Delay => self.delay = (self.delay as i32 + by).clamp(1, 1440) as u32,
            Field::Hour => self.hour = wrap(self.hour, by, 1, 12),
            Field::Minute => self.minute = wrap(self.minute, by, 0, 60),
        }
        self.typed = false;
    }

    /// Type a digit into the focused field: digits build up a number while it
    /// stays in range, otherwise the new digit starts over.
    fn type_digit(&mut self, digit: u32) {
        let Some(field) = self.focus else { return };
        let (value, max) = match field {
            Field::Delay => (&mut self.delay, 1440),
            Field::Hour => (&mut self.hour, 12),
            Field::Minute => (&mut self.minute, 59),
        };
        let longer = *value * 10 + digit;
        *value = if self.typed && longer <= max { longer } else { digit };
        self.typed = true;
    }

    fn finish_typing(&mut self) {
        self.delay = self.delay.max(1);
        self.hour = self.hour.max(1);
        self.focus = None;
    }

    fn submit(&mut self) {
        self.finish_typing();
        let result = self
            .repeat()
            .and_then(|repeat| self.store.put(self.editing, self.action, repeat, self.force));
        self.message = Some(match result {
            Ok(()) => {
                let verb = if self.editing.take().is_some() { "Saved" } else { "Added" };
                self.scroll = self.store.items.len().saturating_sub(ROWS);
                (false, format!("{verb}: {}", self.action.name()))
            }
            Err(e) => (true, e),
        });
    }

    fn edit(&mut self, id: u32) {
        let Some(item) = self.store.items.iter().find(|s| s.id == id).copied() else { return };
        self.editing = Some(id);
        self.action = item.action;
        self.force = item.force;
        self.message = None;
        let time = match item.repeat {
            Repeat::Once { at } => {
                self.mode = Mode::Once;
                at.time()
            }
            Repeat::Daily { time } => {
                self.mode = Mode::Daily;
                time
            }
            Repeat::Weekly { time, days } => {
                self.mode = Mode::Weekly;
                self.days = days;
                time
            }
        };
        let (pm, hour) = time.hour12();
        (self.pm, self.hour, self.minute) = (pm, hour, time.minute());
    }

    fn click(&mut self, hit: Option<Hit>) {
        if !matches!(hit, Some(Hit::Field(_))) {
            self.finish_typing();
        }
        let Some(hit) = hit else { return };
        match hit {
            Hit::Action(a) => self.action = a,
            Hit::Mode(m) => self.mode = m,
            Hit::Preset(minutes) => self.delay = minutes,
            Hit::Field(f) => {
                self.finish_typing();
                self.focus = Some(f);
                self.typed = false;
            }
            Hit::Step(f, by) => self.step(f, by),
            Hit::Pm(pm) => self.pm = pm,
            Hit::Day(d) => self.days ^= 1 << d,
            Hit::Force => self.force = !self.force,
            Hit::Submit => self.submit(),
            Hit::CancelEdit => self.editing = None,
            Hit::Edit(id) => self.edit(id),
            Hit::Toggle(id) => {
                let on = self.store.items.iter().any(|s| s.id == id && !s.enabled);
                self.message = self.store.set_enabled(id, on).err().map(|e| (true, e));
            }
            Hit::Delete(id) => {
                self.store.remove(id);
                if self.editing == Some(id) {
                    self.editing = None;
                }
                self.message = Some((false, "Deleted.".into()));
                self.scroll = self.scroll.min(self.store.items.len().saturating_sub(ROWS));
            }
        }
    }

    fn hit_at(&self, p: POINT) -> Option<Hit> {
        // Later areas are drawn on top of earlier ones, so they win.
        self.hits.iter().rev().find(|(r, _)| win::contains(r, p)).map(|(_, h)| *h)
    }

    /// Pick up changes made by a countdown window, and drop finished ones.
    fn reload(&mut self) {
        self.store = Store::load();
        self.store.prune();
        self.scroll = self.scroll.min(self.store.items.len().saturating_sub(ROWS));
    }
}

fn clock(t: NaiveTime) -> String {
    let (pm, hour) = t.hour12();
    format!("{hour}:{:02} {}", t.minute(), if pm { "PM" } else { "AM" })
}

fn day_word(at: NaiveDateTime, now: NaiveDateTime) -> String {
    match (at.date() - now.date()).num_days() {
        0 => "today".into(),
        1 => "tomorrow".into(),
        _ => at.format("%a %d %b").to_string(),
    }
}

fn when_text(repeat: Repeat, now: NaiveDateTime) -> String {
    match repeat {
        Repeat::Once { at } => format!("Once, {} at {}", day_word(at, now), clock(at.time())),
        Repeat::Daily { time } => format!("Every day at {}", clock(time)),
        Repeat::Weekly { time, days } => {
            let names: Vec<&str> = (0..7).filter(|i| days & (1 << i) != 0).map(|i| DAY_NAMES[i]).collect();
            format!("{} at {}", names.join(", "), clock(time))
        }
    }
}

fn in_text(at: NaiveDateTime, now: NaiveDateTime) -> String {
    let s = (at - now).num_seconds().max(0);
    match s {
        86_400.. => format!("in {}d {}h", s / 86_400, s % 86_400 / 3600),
        3600.. => format!("in {}h {}m", s / 3600, s % 3600 / 60),
        60.. => format!("in {}m {}s", s / 60, s % 60),
        _ => format!("in {s}s"),
    }
}

/// A selectable button.
unsafe fn chip(c: &Canvas, s: &mut State, area: win::Area, label: &str, selected: bool, hit: Hit) {
    let t = c.theme;
    let hovered = s.hover == Some(hit);
    let (fill, text) = match (selected, hovered) {
        (true, false) => (t.accent, t.on_accent),
        (true, true) => (t.accent_hover, t.on_accent),
        (false, false) => (t.surface, t.text),
        (false, true) => (t.hover, t.text),
    };
    c.fill(area, 10, fill);
    c.text(area, label, Font::Bold, text, CENTER);
    s.hits.push((c.rect(area), hit));
}

/// A number with - and + around it.
unsafe fn stepper(c: &Canvas, s: &mut State, x: i32, y: i32, width: i32, field: Field, value: &str) {
    let t = c.theme;
    chip(c, s, (x, y, 30, 34), "\u{2212}", false, Hit::Step(field, -1));
    let box_area = (x + 34, y, width - 68, 34);
    let focused = s.focus == Some(field);
    c.fill(box_area, 10, if focused { t.accent } else { t.surface });
    c.text(box_area, value, Font::Big, if focused { t.on_accent } else { t.text }, CENTER);
    s.hits.push((c.rect(box_area), Hit::Field(field)));
    chip(c, s, (x + width - 30, y, 30, 34), "+", false, Hit::Step(field, 1));
}

unsafe fn draw(c: &Canvas, s: &mut State) {
    let t = c.theme;
    let now = now();
    s.hits.clear();

    // Header.
    c.text((PAD, 12, 220, 30), "Power Scheduler", Font::Title, t.text, LEFT);
    let next = s
        .store
        .items
        .iter()
        .filter(|i| i.enabled)
        .filter_map(|i| i.repeat.next_run(now).map(|at| (at, i.action)))
        .min_by_key(|(at, _)| *at);
    let next = match next {
        Some((at, action)) => format!("{} {}", action.name(), in_text(at, now)),
        None => "Nothing scheduled".into(),
    };
    c.text((PAD + 200, 14, INNER - 200, 28), &next, Font::Bold, t.accent, RIGHT);

    // What.
    c.text((PAD, 52, INNER, 16), "WHAT", Font::Small, t.muted, LEFT);
    let third = (INNER - 16) / 3;
    for (i, action) in Action::ALL.into_iter().enumerate() {
        let area = (PAD + (i as i32 % 3) * (third + 8), 70 + (i as i32 / 3) * 36, third, 30);
        if action.available() {
            chip(c, s, area, action.name(), s.action == action, Hit::Action(action));
        } else {
            c.fill(area, 10, t.surface);
            c.text(area, action.name(), Font::Normal, t.muted, CENTER);
        }
    }

    // When.
    c.text((PAD, 144, INNER, 16), "WHEN", Font::Small, t.muted, LEFT);
    let quarter = (INNER - 24) / 4;
    let modes = [(Mode::Timer, "Timer"), (Mode::Once, "Once"), (Mode::Daily, "Daily"), (Mode::Weekly, "Weekly")];
    for (i, (mode, label)) in modes.into_iter().enumerate() {
        chip(c, s, (PAD + i as i32 * (quarter + 8), 162, quarter, 30), label, s.mode == mode, Hit::Mode(mode));
    }
    if s.mode == Mode::Timer {
        let fifth = (INNER - 32) / 5;
        for (i, (minutes, label)) in PRESETS.into_iter().enumerate() {
            let area = (PAD + i as i32 * (fifth + 8), 202, fifth, 34);
            chip(c, s, area, label, s.delay == minutes, Hit::Preset(minutes));
        }
        c.text((PAD, 242, 90, 34), "Or after", Font::Normal, t.muted, LEFT);
        let value = s.delay.to_string();
        stepper(c, s, PAD + 70, 242, 160, Field::Delay, &value);
        c.text((PAD + 240, 242, 80, 34), "minutes", Font::Normal, t.muted, LEFT);
    } else {
        let hour = s.hour.to_string();
        let minute = format!("{:02}", s.minute);
        stepper(c, s, PAD, 202, 128, Field::Hour, &hour);
        c.text((PAD + 128, 202, 16, 34), ":", Font::Big, t.text, CENTER);
        stepper(c, s, PAD + 144, 202, 128, Field::Minute, &minute);
        chip(c, s, (PAD + 288, 202, 56, 34), "AM", !s.pm, Hit::Pm(false));
        chip(c, s, (PAD + 352, 202, 56, 34), "PM", s.pm, Hit::Pm(true));
        if s.mode == Mode::Weekly {
            let seventh = (INNER - 36) / 7;
            for (i, name) in DAY_NAMES.into_iter().enumerate() {
                let area = (PAD + i as i32 * (seventh + 6), 244, seventh, 30);
                chip(c, s, area, name, s.days & (1 << i) != 0, Hit::Day(i as u8));
            }
        } else {
            let hint = match s.mode {
                Mode::Once => match (Repeat::Daily { time: s.time() }).next_run(now) {
                    Some(at) => format!("Runs {} at {}", day_word(at, now), clock(at.time())),
                    None => String::new(),
                },
                _ => format!("Runs every day at {}", clock(s.time())),
            };
            c.text((PAD, 244, INNER, 30), &hint, Font::Normal, t.muted, LEFT);
        }
    }

    // Options and the main button.
    if s.action.can_force() {
        let tick = (PAD, 285, 16, 16);
        c.fill(tick, 6, if s.force { t.accent } else { t.surface });
        if s.force {
            c.text(tick, "\u{2713}", Font::Bold, t.on_accent, CENTER);
        }
        let label = "Force close apps (unsaved work is lost)";
        c.text((PAD + 24, 282, 300, 22), label, Font::Normal, t.muted, LEFT);
        s.hits.push((c.rect((PAD, 282, 320, 22)), Hit::Force));
    }
    if s.editing.is_some() {
        chip(c, s, (PAD, 312, 120, 36), "Cancel", false, Hit::CancelEdit);
        chip(c, s, (PAD + 128, 312, INNER - 128, 36), "Save changes", true, Hit::Submit);
    } else {
        chip(c, s, (PAD, 312, INNER, 36), "Add schedule", true, Hit::Submit);
    }
    if let Some((error, text)) = &s.message {
        let color = if *error { t.warning } else { t.muted };
        c.text((PAD, 351, INNER, 18), text, Font::Normal, color, CENTER);
    }

    // The list.
    c.text((PAD, 372, INNER, 16), "YOUR SCHEDULES", Font::Small, t.muted, LEFT);
    if s.store.items.is_empty() {
        c.fill((PAD, 392, INNER, 46), 10, t.surface);
        c.text((PAD, 392, INNER, 46), "No schedules yet.", Font::Normal, t.muted, CENTER);
    }
    let visible: Vec<Schedule> = s.store.items.iter().skip(s.scroll).take(ROWS).copied().collect();
    for (row, item) in visible.into_iter().enumerate() {
        let y = 392 + row as i32 * 51;
        let area = (PAD, y, INNER, 46);
        let selected = s.editing == Some(item.id);
        let hovered = s.hover == Some(Hit::Edit(item.id));
        c.fill(area, 10, if selected || hovered { t.hover } else { t.surface });
        s.hits.push((c.rect(area), Hit::Edit(item.id)));
        let name = if item.force { format!("{} (force)", item.action.name()) } else { item.action.name().into() };
        let title_color = if item.enabled { t.text } else { t.muted };
        c.text((PAD + 12, y + 4, 200, 20), &name, Font::Bold, title_color, LEFT);
        c.text((PAD + 12, y + 23, 238, 18), &when_text(item.repeat, now), Font::Normal, t.muted, LEFT);
        let status = match item.repeat.next_run(now) {
            Some(at) if item.enabled => in_text(at, now),
            _ => "off".into(),
        };
        c.text((PAD + 222, y + 4, 90, 20), &status, Font::Normal, t.accent, RIGHT);
        // On / off switch.
        let (x, sy) = (PAD + 322, y + 13);
        c.fill((x, sy, 40, 20), 20, if item.enabled { t.accent } else { t.muted });
        let knob = if item.enabled { x + 22 } else { x + 2 };
        c.fill((knob, sy + 2, 16, 16), 16, t.background);
        s.hits.push((c.rect((x - 4, y + 4, 48, 38)), Hit::Toggle(item.id)));
        let close = (PAD + INNER - 36, y + 9, 28, 28);
        if s.hover == Some(Hit::Delete(item.id)) {
            c.fill(close, 10, t.warning);
            c.text(close, "\u{2715}", Font::Bold, t.background, CENTER);
        } else {
            c.text(close, "\u{2715}", Font::Bold, t.muted, CENTER);
        }
        s.hits.push((c.rect(close), Hit::Delete(item.id)));
    }
    let hidden = s.store.items.len().saturating_sub(ROWS);
    let footer = if hidden > 0 {
        format!("{hidden} more. Scroll with the mouse wheel.")
    } else {
        "Schedules run even when this window is closed.".into()
    };
    c.text((PAD, 596 - 4, INNER, 16), &footer, Font::Normal, t.muted, CENTER);
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Borrow the state. Never call a window function inside `f`.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

pub fn show() {
    unsafe {
        let _mutex = CreateMutexW(null(), 0, win::wide("PowerSchedulerTIT-window").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(win::wide(CLASS).as_ptr(), null());
            if !other.is_null() {
                ShowWindow(other, SW_RESTORE);
                SetForegroundWindow(other);
            }
            return;
        }
        STATE.with(|s| *s.borrow_mut() = Some(State::new()));
        let hwnd = win::create_window(CLASS, "Power Scheduler", proc, WIDTH, HEIGHT, 0);
        if hwnd.is_null() {
            return;
        }
        ShowWindow(hwnd, SW_SHOW);
        SetTimer(hwnd, 1, 1000, None);
        win::run_loop();
    }
}

unsafe fn repaint(hwnd: HWND) {
    InvalidateRect(hwnd, null(), 0);
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let canvas = Canvas::begin(hwnd);
            with(|s| draw(&canvas, s));
            drop(canvas);
            0
        }
        WM_ERASEBKGND => 1,
        WM_TIMER => {
            with(State::reload);
            repaint(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            let p = win::point(lp);
            let changed = with(|s| {
                let hover = s.hit_at(p);
                std::mem::replace(&mut s.hover, hover) != hover
            });
            if changed == Some(true) {
                repaint(hwnd);
            }
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut tme);
            0
        }
        WM_MOUSELEAVE => {
            with(|s| s.hover = None);
            repaint(hwnd);
            0
        }
        WM_SETCURSOR if (lp & 0xFFFF) as u32 == HTCLIENT && with(|s| s.hover.is_some()) == Some(true) => {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            1
        }
        WM_LBUTTONUP => {
            let p = win::point(lp);
            with(|s| {
                let hit = s.hit_at(p);
                s.click(hit);
            });
            repaint(hwnd);
            0
        }
        WM_MOUSEWHEEL => {
            let up = ((wp >> 16) & 0xFFFF) as i16 > 0;
            // Wheel positions are in screen coordinates.
            let mut p = win::point(lp);
            ScreenToClient(hwnd, &mut p);
            with(|s| match s.hit_at(p) {
                Some(Hit::Field(f) | Hit::Step(f, _)) => s.step(f, if up { 1 } else { -1 }),
                _ => {
                    let last = s.store.items.len().saturating_sub(ROWS);
                    s.scroll = if up { s.scroll.saturating_sub(1) } else { (s.scroll + 1).min(last) };
                }
            });
            repaint(hwnd);
            0
        }
        WM_CHAR => {
            with(|s| match char::from_u32(wp as u32) {
                Some(c) if c.is_ascii_digit() => s.type_digit(c.to_digit(10).unwrap_or(0)),
                Some('\u{8}') => match s.focus {
                    Some(Field::Delay) => s.delay /= 10,
                    Some(Field::Hour) => s.hour /= 10,
                    Some(Field::Minute) => s.minute /= 10,
                    None => {}
                },
                Some('\r') => s.submit(),
                Some('\u{1B}') => {
                    s.finish_typing();
                    s.editing = None;
                }
                _ => {}
            });
            repaint(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

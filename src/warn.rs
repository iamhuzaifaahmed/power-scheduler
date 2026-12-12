//! The countdown shown when a scheduled time arrives.

use std::cell::RefCell;
use std::ptr::null;

use chrono::TimeDelta;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::power::{self, Action};
use crate::schedule::{now, Repeat, Store};
use crate::win::{self, Canvas, Font, CENTER};

const WIDTH: i32 = 400;
const HEIGHT: i32 = 210;
const DELAY_MINUTES: i64 = 10;

#[derive(Clone, Copy, PartialEq)]
enum Button {
    Cancel,
    Delay,
    Now,
}

struct State {
    action: Action,
    force: bool,
    dry_run: bool,
    seconds: u32,
    hits: Vec<(RECT, Button)>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub fn show(action: Action, force: bool, dry_run: bool) {
    let seconds = if action == Action::Lock { 10 } else { 60 };
    STATE.with(|s| *s.borrow_mut() = Some(State { action, force, dry_run, seconds, hits: Vec::new() }));
    let title = if dry_run { "Power Scheduler (test)" } else { "Power Scheduler" };
    unsafe {
        let hwnd = win::create_window("PSWarning", title, proc, WIDTH, HEIGHT, WS_EX_TOPMOST);
        if hwnd.is_null() {
            return;
        }
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        MessageBeep(MB_ICONWARNING);
        SetTimer(hwnd, 1, 1000, None);
        win::run_loop();
    }
}

/// Close the window, then act (so the window is not left on screen).
unsafe fn act(hwnd: HWND) {
    let Some((action, force, dry_run)) =
        STATE.with(|s| s.borrow().as_ref().map(|s| (s.action, s.force, s.dry_run)))
    else {
        return;
    };
    KillTimer(hwnd, 1);
    ShowWindow(hwnd, SW_HIDE);
    if !dry_run && !power::execute(action, force) {
        let text = win::wide(&format!("Windows could not {} this PC.", action.name().to_lowercase()));
        let title = win::wide("Power Scheduler");
        MessageBoxW(hwnd, text.as_ptr(), title.as_ptr(), MB_ICONERROR);
    }
    DestroyWindow(hwnd);
}

unsafe fn delay(hwnd: HWND) {
    let Some((action, force, dry_run)) =
        STATE.with(|s| s.borrow().as_ref().map(|s| (s.action, s.force, s.dry_run)))
    else {
        return;
    };
    KillTimer(hwnd, 1);
    // A test countdown must not turn into a real one when delayed.
    if dry_run {
        std::env::set_var("PS_DRY_RUN", "1");
    }
    let at = now() + TimeDelta::minutes(DELAY_MINUTES);
    if let Err(e) = Store::load().put(None, action, Repeat::Once { at }, force) {
        let text = win::wide(&format!("Could not set the delay, so nothing will happen.\n\n{e}"));
        let title = win::wide("Power Scheduler");
        MessageBoxW(hwnd, text.as_ptr(), title.as_ptr(), MB_ICONERROR);
    }
    DestroyWindow(hwnd);
}

unsafe fn paint(hwnd: HWND) {
    let canvas = Canvas::begin(hwnd);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(s) = s.as_mut() else { return };
        let t = canvas.theme;
        let heading = format!("{} in", s.action.name());
        canvas.text((0, 18, WIDTH, 26), &heading, Font::Big, t.text, CENTER);
        canvas.text((0, 46, WIDTH, 60), &format!("{}s", s.seconds), Font::Huge, t.warning, CENTER);
        let note = if s.force && s.action.can_force() {
            "Unsaved work will be lost. Save it now."
        } else {
            "Save your work now."
        };
        canvas.text((0, 108, WIDTH, 22), note, Font::Normal, t.muted, CENTER);
        s.hits.clear();
        let delay = format!("Delay {DELAY_MINUTES} min");
        let now_label = format!("{} now", s.action.name());
        let buttons = [(16, 108, "Cancel", Button::Cancel), (132, 116, delay.as_str(), Button::Delay)];
        for (x, w, label, button) in buttons {
            let area = (x, 150, w, 40);
            canvas.fill(area, 10, t.surface);
            canvas.text(area, label, Font::Bold, t.text, CENTER);
            s.hits.push((canvas.rect(area), button));
        }
        let area = (256, 150, 128, 40);
        canvas.fill(area, 10, t.accent);
        canvas.text(area, &now_label, Font::Bold, t.on_accent, CENTER);
        s.hits.push((canvas.rect(area), Button::Now));
    });
    drop(canvas);
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_TIMER => {
            let done = STATE.with(|s| {
                s.borrow_mut().as_mut().is_some_and(|s| {
                    s.seconds = s.seconds.saturating_sub(1);
                    s.seconds == 0
                })
            });
            if done {
                act(hwnd);
            } else {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            let p = win::point(lp);
            let hit = STATE.with(|s| {
                s.borrow().as_ref().and_then(|s| s.hits.iter().find(|h| win::contains(&h.0, p)).map(|h| h.1))
            });
            match hit {
                Some(Button::Cancel) => {
                    DestroyWindow(hwnd);
                }
                Some(Button::Delay) => delay(hwnd),
                Some(Button::Now) => act(hwnd),
                None => {}
            }
            0
        }
        // Esc cancels, like closing the window.
        WM_KEYDOWN if wp == 0x1B => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

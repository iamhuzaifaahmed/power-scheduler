//! Power Scheduler: shut down, restart, sleep, hibernate, lock or sign out on
//! a schedule.
//!
//! Schedules are Windows Task Scheduler tasks, so nothing has to keep running:
//! this exe is the manager, and each task starts it again to show a countdown
//! warning before the action happens.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod power;
mod schedule;
mod warn;
mod win;
mod window;

use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

fn main() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let value = |flag: &str| {
        args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(String::as_str)
    };

    if has("--remove-tasks") {
        // Used by the uninstaller.
        schedule::Store::load().remove_all_tasks();
    } else if let Some(action) = value("--run").and_then(power::Action::from_arg) {
        // Started by a scheduled task. The arguments say everything needed.
        if has("--once") {
            if let Some(id) = value("--id").and_then(|v| v.parse().ok()) {
                schedule::Store::load().remove(id);
            }
        }
        warn::show(action, has("--force"), has("--dry-run"));
    } else {
        window::show();
    }
}

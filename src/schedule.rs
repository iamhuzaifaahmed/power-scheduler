//! The schedule list and its Task Scheduler tasks.
//!
//! The list (`%APPDATA%\PowerSchedulerTIT\schedules.json`) is what the window
//! shows; every enabled entry has a task named `PowerSchedulerTIT\<id>`.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use chrono::{Datelike, Days, NaiveDateTime, NaiveTime, TimeDelta};
use serde::{Deserialize, Serialize};

use crate::power::{Action, NO_WINDOW};

const FOLDER: &str = "PowerSchedulerTIT";
pub const DAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const XML_DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Repeat {
    Once { at: NaiveDateTime },
    Daily { time: NaiveTime },
    /// `days`: bit 0 is Sunday.
    Weekly { time: NaiveTime, days: u8 },
}

impl Repeat {
    pub fn next_run(self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        match self {
            Repeat::Once { at } => (at > now).then_some(at),
            Repeat::Daily { time } => next_on(now, time, 0x7F),
            Repeat::Weekly { time, days } => next_on(now, time, days),
        }
    }
}

fn next_on(now: NaiveDateTime, time: NaiveTime, days: u8) -> Option<NaiveDateTime> {
    (0..=7)
        .filter_map(|i| now.date().checked_add_days(Days::new(i)))
        .filter(|d| days & (1 << d.weekday().num_days_from_sunday()) != 0)
        .map(|d| d.and_time(time))
        .find(|t| *t > now)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Schedule {
    pub id: u32,
    pub action: Action,
    pub repeat: Repeat,
    pub enabled: bool,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub items: Vec<Schedule>,
    #[serde(default)]
    next_id: u32,
    /// Exe the tasks were created for, to repair them if it moves.
    #[serde(default)]
    exe: String,
}

pub fn now() -> NaiveDateTime {
    chrono::Local::now().naive_local()
}

fn path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(FOLDER)
        .join("schedules.json")
}

fn exe() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

impl Store {
    pub fn load() -> Self {
        std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self) {
        let target = path();
        let Ok(text) = serde_json::to_string_pretty(self) else { return };
        let tmp = target.with_extension("tmp");
        let _ = target
            .parent()
            .map(std::fs::create_dir_all)
            .unwrap_or(Ok(()))
            .and_then(|_| std::fs::write(&tmp, text))
            .and_then(|_| std::fs::rename(&tmp, &target));
    }

    /// Add a schedule, or replace the one with `editing`'s id. The task is
    /// created first, so the list never shows something that will not happen.
    pub fn put(&mut self, editing: Option<u32>, action: Action, repeat: Repeat, force: bool) -> Result<(), String> {
        let editing = editing.filter(|id| self.items.iter().any(|s| s.id == *id));
        let id = editing.unwrap_or(self.next_id + 1);
        let item = Schedule { id, action, repeat, enabled: true, force: force && action.can_force() };
        create_task(&item)?;
        match self.items.iter_mut().find(|s| s.id == id) {
            Some(slot) => *slot = item,
            None => {
                self.next_id = id;
                self.items.push(item);
            }
        }
        self.exe = exe();
        self.save();
        Ok(())
    }

    pub fn set_enabled(&mut self, id: u32, on: bool) -> Result<(), String> {
        let Some(item) = self.items.iter_mut().find(|s| s.id == id) else { return Ok(()) };
        if on {
            // A one-time schedule switched on late means the next such time.
            if let Repeat::Once { at } = item.repeat {
                if at <= now() {
                    let next = next_on(now(), at.time(), 0x7F).ok_or("No next time")?;
                    item.repeat = Repeat::Once { at: next };
                }
            }
            item.enabled = true;
            if let Err(e) = create_task(item) {
                item.enabled = false;
                return Err(e);
            }
        } else {
            item.enabled = false;
            delete_task(id);
        }
        self.save();
        Ok(())
    }

    pub fn remove(&mut self, id: u32) {
        delete_task(id);
        self.items.retain(|s| s.id != id);
        self.save();
    }

    /// Drop one-time schedules whose time has gone by.
    pub fn prune(&mut self) {
        let limit = now() - TimeDelta::seconds(60);
        let expired: Vec<u32> = self
            .items
            .iter()
            .filter(|s| s.enabled && matches!(s.repeat, Repeat::Once { at } if at < limit))
            .map(|s| s.id)
            .collect();
        for id in expired {
            self.remove(id);
        }
    }

    pub fn repair_tasks(&mut self) {
        if self.items.is_empty() || self.exe == exe() {
            return;
        }
        for item in self.items.iter().filter(|s| s.enabled) {
            let _ = create_task(item);
        }
        self.exe = exe();
        self.save();
    }

    pub fn remove_all_tasks(&self) {
        for item in &self.items {
            delete_task(item.id);
        }
    }
}

fn task_name(id: u32) -> String {
    format!("{FOLDER}\\{id}")
}

fn schtasks(args: &[&str]) -> Result<(), String> {
    let out = Command::new("schtasks.exe")
        .args(args)
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn create_task(item: &Schedule) -> Result<(), String> {
    let dry_run = std::env::var_os("PS_DRY_RUN").is_some();
    let xml = task_xml(item, &exe(), &current_user(), dry_run);
    let file = std::env::temp_dir().join(format!("{FOLDER}-{}.xml", item.id));
    // Task Scheduler wants UTF-16 with a byte order mark.
    let bytes: Vec<u8> = std::iter::once(0xFEFFu16)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    let result = schtasks(&["/Create", "/TN", &task_name(item.id), "/XML", &file.display().to_string(), "/F"]);
    let _ = std::fs::remove_file(&file);
    result
}

fn delete_task(id: u32) {
    // Fails harmlessly when the task is already gone.
    let _ = schtasks(&["/Delete", "/TN", &task_name(id), "/F"]);
}

fn current_user() -> String {
    let var = |k| std::env::var(k).unwrap_or_default();
    format!("{}\\{}", var("USERDOMAIN"), var("USERNAME"))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn task_xml(item: &Schedule, exe: &str, user: &str, dry_run: bool) -> String {
    let stamp = |t: NaiveDateTime| t.format("%Y-%m-%dT%H:%M:%S").to_string();
    let today = now().date();
    let trigger = match item.repeat {
        Repeat::Once { at } => format!("<TimeTrigger><StartBoundary>{}</StartBoundary></TimeTrigger>", stamp(at)),
        Repeat::Daily { time } => format!(
            "<CalendarTrigger><StartBoundary>{}</StartBoundary>\
             <ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay></CalendarTrigger>",
            stamp(today.and_time(time))
        ),
        Repeat::Weekly { time, days } => {
            let list: String = (0..7).filter(|i| days & (1 << i) != 0).map(|i| format!("<{}/>", XML_DAYS[i])).collect();
            format!(
                "<CalendarTrigger><StartBoundary>{}</StartBoundary><ScheduleByWeek>\
                 <DaysOfWeek>{list}</DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek></CalendarTrigger>",
                stamp(today.and_time(time))
            )
        }
    };
    let mut arguments = format!("--run {} --id {}", item.action.arg(), item.id);
    if matches!(item.repeat, Repeat::Once { .. }) {
        arguments.push_str(" --once");
    }
    if item.force {
        arguments.push_str(" --force");
    }
    if dry_run {
        arguments.push_str(" --dry-run");
    }
    // StartWhenAvailable is off on purpose: a PC that was off at the set time
    // must not shut down as soon as it is switched on again.
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Power Scheduler: {name}</Description></RegistrationInfo>
  <Triggers>{trigger}</Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>false</StartWhenAvailable>
    <ExecutionTimeLimit>PT1H</ExecutionTimeLimit>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>{arguments}</Arguments></Exec></Actions>
</Task>"#,
        name = item.action.name(),
        user = escape(user),
        exe = escape(exe),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    /// 2026-12-13 is a Sunday.
    fn at(day: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap().and_hms_opt(h, m, 0).unwrap()
    }

    fn time(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn next_runs() {
        let now = at(13, 22, 0);
        assert_eq!(Repeat::Once { at: at(13, 21, 0) }.next_run(now), None);
        assert_eq!(Repeat::Daily { time: time(23, 0) }.next_run(now), Some(at(13, 23, 0)));
        assert_eq!(Repeat::Daily { time: time(21, 0) }.next_run(now), Some(at(14, 21, 0)));
        // Sunday only, already past today: a week later.
        assert_eq!(Repeat::Weekly { time: time(21, 0), days: 1 }.next_run(now), Some(at(20, 21, 0)));
        // Friday only.
        assert_eq!(Repeat::Weekly { time: time(9, 0), days: 1 << 5 }.next_run(now), Some(at(18, 9, 0)));
        assert_eq!(Repeat::Weekly { time: time(9, 0), days: 0 }.next_run(now), None);
    }

    #[test]
    fn task_xml_carries_the_choices() {
        let item = Schedule {
            id: 7,
            action: Action::Restart,
            repeat: Repeat::Weekly { time: time(23, 30), days: 0b000_0011 },
            enabled: true,
            force: true,
        };
        let xml = task_xml(&item, r"C:\A & B\PowerScheduler.exe", r"PC\me", false);
        assert!(xml.contains("<Sunday/><Monday/>"));
        assert!(xml.contains("T23:30:00"));
        assert!(xml.contains(r"C:\A &amp; B\PowerScheduler.exe"));
        assert!(xml.contains("<Arguments>--run restart --id 7 --force</Arguments>"));
        assert!(xml.contains("<StartWhenAvailable>false</StartWhenAvailable>"));
    }
}

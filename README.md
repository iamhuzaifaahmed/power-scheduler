# Power Scheduler

Shut down, restart, sleep, hibernate, lock or sign out on a schedule.
Free and small, for Windows 10 / 11 (64-bit).

<img src="docs/screenshot.png" alt="Power Scheduler window" width="420">

## Download

**[⬇ Download PowerScheduler-Setup.exe](https://github.com/iamhuzaifaahmed/power-scheduler/releases/latest/download/PowerScheduler-Setup.exe)**

1. Run the downloaded file. No administrator password and no other software
   needed.
2. If Windows shows **"Windows protected your PC"**, click **More info**, then
   **Run anyway**. The installer is not code-signed, so Windows does not know
   it yet.

To remove it: Windows Settings → Apps → Power Scheduler → Uninstall. This also
removes the scheduled tasks.

## Use

1. Pick **what** should happen.
2. Pick **when**: after a delay (Timer), once, daily, or on chosen weekdays.
3. Click **Add schedule**.

In the list: click a row to edit it, use the switch to turn it off and on, and
✕ to delete it.

When the time comes a 60 second countdown appears (10 seconds for Lock), with
**Cancel**, **Delay 10 min** and **do it now**.

## Good to know

- Schedules are Windows Task Scheduler tasks, so the app does not need to stay
  open.
- A time that passes while the PC is off or asleep is skipped.
- You have to be signed in to Windows.
- It cannot switch a PC on.
- **Force close apps** is off by default, so an app with unsaved work can hold
  up a shut down. Switched on, unsaved work is lost.

## Build from source

Needs stable Rust (MSVC) and Inno Setup 6.

    powershell -ExecutionPolicy Bypass -File installer\build.ps1

The setup file is written to `installer\Output\`.

## License

[MIT](LICENSE)

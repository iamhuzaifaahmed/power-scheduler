//! The power actions themselves.

use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::{null, null_mut};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::System::Power::{IsPwrHibernateAllowed, IsPwrSuspendAllowed, SetSuspendState};
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub const NO_WINDOW: u32 = 0x0800_0000; // CREATE_NO_WINDOW

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Shutdown,
    Restart,
    Sleep,
    Hibernate,
    Lock,
    SignOut,
}

impl Action {
    pub const ALL: [Action; 6] =
        [Self::Shutdown, Self::Restart, Self::Sleep, Self::Hibernate, Self::Lock, Self::SignOut];

    pub fn name(self) -> &'static str {
        match self {
            Self::Shutdown => "Shut down",
            Self::Restart => "Restart",
            Self::Sleep => "Sleep",
            Self::Hibernate => "Hibernate",
            Self::Lock => "Lock",
            Self::SignOut => "Sign out",
        }
    }

    pub fn arg(self) -> &'static str {
        match self {
            Self::Shutdown => "shutdown",
            Self::Restart => "restart",
            Self::Sleep => "sleep",
            Self::Hibernate => "hibernate",
            Self::Lock => "lock",
            Self::SignOut => "signout",
        }
    }

    pub fn from_arg(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.arg() == s)
    }

    /// Only these close programs, so only these can be forced.
    pub fn can_force(self) -> bool {
        matches!(self, Self::Shutdown | Self::Restart | Self::SignOut)
    }

    /// False where this PC does not support the action.
    pub fn available(self) -> bool {
        unsafe {
            match self {
                Self::Sleep => IsPwrSuspendAllowed(),
                Self::Hibernate => IsPwrHibernateAllowed(),
                _ => true,
            }
        }
    }
}

/// Do it now. Returns false if Windows refused.
pub fn execute(action: Action, force: bool) -> bool {
    let shutdown = |switches: &[&str]| {
        let mut cmd = Command::new("shutdown.exe");
        cmd.args(switches).creation_flags(NO_WINDOW);
        if force && action.can_force() {
            cmd.arg("/f");
        }
        cmd.status().map(|s| s.success()).unwrap_or(false)
    };
    match action {
        Action::Shutdown => shutdown(&["/s", "/t", "0"]),
        Action::Restart => shutdown(&["/r", "/t", "0"]),
        Action::Hibernate => shutdown(&["/h"]),
        Action::SignOut => shutdown(&["/l"]),
        Action::Lock => unsafe { LockWorkStation() != 0 },
        Action::Sleep => unsafe {
            enable_shutdown_privilege();
            SetSuspendState(false, false, false)
        },
    }
}

/// `SetSuspendState` needs a privilege that is present but switched off.
unsafe fn enable_shutdown_privilege() {
    let mut token: HANDLE = null_mut();
    if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) == 0 {
        return;
    }
    let mut luid: LUID = std::mem::zeroed();
    let name = crate::win::wide("SeShutdownPrivilege");
    if LookupPrivilegeValueW(null(), name.as_ptr(), &mut luid) != 0 {
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
        };
        AdjustTokenPrivileges(token, 0, &privileges, 0, null_mut(), null_mut());
    }
    CloseHandle(token);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_arguments_round_trip() {
        for action in Action::ALL {
            assert_eq!(Action::from_arg(action.arg()), Some(action));
        }
    }
}

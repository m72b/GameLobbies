// "Launch on boot": a per-user Run entry (HKCU only, never HKLM) running `"<exe>" --autostart`.
// The setting is the source of truth: the real registry value is made to match it at startup and on
// every settings save. The installer's uninstaller removes the same value.

use std::path::Path;

pub const VALUE_NAME: &str = "GameLobbies";
pub const OLD_VALUE_NAME: &str = "Game Lobby";
pub const FLAG: &str = "--autostart";

pub fn run_value(exe: &Path) -> String {
    let path = exe.to_string_lossy();
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    format!("\"{path}\" {FLAG}")
}

pub fn started_by_autostart<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|arg| arg.as_ref() == FLAG)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    Keep,
    Write(String),
    Remove,
}

pub fn plan(enabled: bool, current: Option<&str>, exe: &Path) -> Plan {
    match (enabled, current) {
        (true, current) => {
            let wanted = run_value(exe);
            if current == Some(wanted.as_str()) {
                Plan::Keep
            } else {
                Plan::Write(wanted)
            }
        }
        (false, Some(_)) => Plan::Remove,
        (false, None) => Plan::Keep,
    }
}

pub fn plan_old(old: Option<&str>) -> Plan {
    match old {
        Some(_) => Plan::Remove,
        None => Plan::Keep,
    }
}

pub fn reconcile(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Could not find the app path: {e}"))?;
    let current =
        registry::read(VALUE_NAME).map_err(|e| format!("Could not read the startup entry: {e}"))?;
    match plan(enabled, current.as_deref(), &exe) {
        Plan::Keep => {}
        Plan::Write(value) => {
            log::info!("Launch on boot: writing the startup entry.");
            registry::write(VALUE_NAME, &value)
                .map_err(|e| format!("Could not write the startup entry: {e}"))?;
        }
        Plan::Remove => {
            log::info!("Launch on boot: removing the startup entry.");
            registry::remove(VALUE_NAME)
                .map_err(|e| format!("Could not remove the startup entry: {e}"))?;
        }
    }
    let old = registry::read(OLD_VALUE_NAME)
        .map_err(|e| format!("Could not read the old startup entry: {e}"))?;
    if plan_old(old.as_deref()) == Plan::Remove {
        log::info!("Launch on boot: removing the startup entry of the old name.");
        registry::remove(OLD_VALUE_NAME)
            .map_err(|e| format!("Could not remove the old startup entry: {e}"))?;
    }
    Ok(())
}

#[cfg(windows)]
mod registry {
    use std::io;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
    use winreg::RegKey;

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

    pub fn read(name: &str) -> io::Result<Option<String>> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = match hkcu.open_subkey_with_flags(RUN_KEY, KEY_READ) {
            Ok(key) => key,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        match key.get_value::<String, _>(name) {
            Ok(value) => Ok(Some(value)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn write(name: &str, value: &str) -> io::Result<()> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
        key.set_value(name, &value)
    }

    pub fn remove(name: &str) -> io::Result<()> {
        let key = match RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_SET_VALUE)
        {
            Ok(key) => key,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        match key.delete_value(name) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(not(windows))]
mod registry {
    use std::io;

    pub fn read(_: &str) -> io::Result<Option<String>> {
        Ok(None)
    }
    pub fn write(_: &str, _: &str) -> io::Result<()> {
        Ok(())
    }
    pub fn remove(_: &str) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "autostart.tests.rs"]
mod tests;

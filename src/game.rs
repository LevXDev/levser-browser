//! Game Mode: notices that a game is running, so that Levser can step aside until it closes.
use crate::engine::{process_list, Env};
use std::cell::{Cell, RefCell};
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

thread_local! {
    /// The running game: process and program file.
    static NOW: RefCell<Option<(u32, String)>> = const { RefCell::new(None) };
    /// The program in front that was looked up last, and whether Windows lists it as a game.
    static LAST: Cell<(u32, bool)> = const { Cell::new((0, false)) };
    /// Turned on by hand; stays on until turned off by hand.
    static FORCED: Cell<bool> = const { Cell::new(false) };
    /// The game for which the user turned the mode off.
    static REFUSED: Cell<u32> = const { Cell::new(0) };
    /// Processes given a lower priority, with the priority they had.
    static LOWERED: RefCell<Vec<(u32, u32)>> = const { RefCell::new(Vec::new()) };
}

/// Folders and programs that are games even when Windows does not know them.
const PLACES: [&str; 4] = ["\\steamapps\\common\\", "\\xboxgames\\", "\\gog galaxy\\games\\", "\\robloxplayerbeta.exe"];
/// Programs that use the graphics card in full screen without being games.
const OTHERS: [&str; 16] = [
    "chrome", "msedge", "firefox", "opera", "brave", "vivaldi", "levser", "vlc", "mpc-hc64", "mpv", "explorer", "powerpnt", "obs64", "robloxstudiobeta",
    "wallpaper32", "wallpaper64",
];

/// Decide from the program file. `listed`: games known to Windows; `full`: it owns the whole screen right now.
fn is_game(path: &str, listed: &[String], full: bool) -> bool {
    let p = path.to_lowercase();
    let name = p.rsplit('\\').next().unwrap_or("").trim_end_matches(".exe");
    !name.is_empty() && !OTHERS.contains(&name) && (full || PLACES.iter().any(|d| p.contains(d)) || listed.iter().any(|l| l.to_lowercase() == p))
}

fn exe_of(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024u32);
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        ok.ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]))
    }
}

/// The games that Windows' own Game Bar has recognized on this computer.
fn listed() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("System\\GameConfigStore\\Children"), None, KEY_READ, &mut root) != ERROR_SUCCESS {
            return out;
        }
        for i in 0..2000 {
            let (mut name, mut n) = ([0u16; 256], 256u32);
            if RegEnumKeyExW(root, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            let (mut b, mut size) = ([0u16; 1024], 2048u32);
            let key = HSTRING::from_wide(&name[..n as usize]);
            if RegGetValueW(root, PCWSTR(key.as_ptr()), w!("MatchedExeFullPath"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut size)) == ERROR_SUCCESS {
                out.push(String::from_utf16_lossy(&b[..(size as usize / 2).saturating_sub(1)]));
            }
        }
        let _ = RegCloseKey(root);
    }
    out
}

/// Called every few seconds. True while a game runs, or while the mode was turned on by hand.
pub fn poll(auto: bool) -> bool {
    let gone = NOW.with_borrow(|n| n.as_ref().is_some_and(|(pid, exe)| exe_of(*pid).as_ref() != Some(exe)));
    if gone || !auto {
        NOW.set(None);
        REFUSED.set(0);
    }
    if auto && NOW.with_borrow(Option::is_none) {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
        if pid != 0 && pid != std::process::id() {
            let full = unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
            let exe = if full || LAST.get().0 != pid { exe_of(pid) } else { None };
            if let Some(exe) = &exe {
                LAST.set((pid, is_game(exe, &listed(), full)));
            }
            if LAST.get() == (pid, true) {
                NOW.set(exe.or_else(|| exe_of(pid)).map(|e| (pid, e)));
            }
        }
    }
    on()
}

pub fn on() -> bool {
    FORCED.get() || NOW.with_borrow(|n| n.as_ref().is_some_and(|g| g.0 != REFUSED.get()))
}

/// Name of the running game, or empty.
pub fn name() -> String {
    NOW.with_borrow(|n| n.as_ref().map(|g| g.1.rsplit('\\').next().unwrap_or("").trim_end_matches(".exe").to_string())).unwrap_or_default()
}

/// Turn the mode on or off by hand.
pub fn toggle() {
    if on() {
        FORCED.set(false);
        REFUSED.set(NOW.with_borrow(|n| n.as_ref().map_or(0, |g| g.0)));
    } else {
        FORCED.set(true);
    }
}

/// Give the game the processor first. Sound and network keep their priority, so that music does not stutter.
pub fn step_aside(env: Option<&Env>) {
    LOWERED.with_borrow_mut(|l| {
        for pid in process_list(env).into_iter().filter(|p| p.1 != "Mesin web: jaringan/audio/penyimpanan").map(|p| p.0).chain([std::process::id()]) {
            if l.iter().any(|x| x.0 == pid) {
                continue;
            }
            unsafe {
                let Ok(h) = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { continue };
                let was = GetPriorityClass(h);
                if was == NORMAL_PRIORITY_CLASS.0 && SetPriorityClass(h, BELOW_NORMAL_PRIORITY_CLASS).is_ok() {
                    l.push((pid, was));
                }
                let _ = CloseHandle(h);
            }
        }
    });
}

/// The game is over: the processes that are still ours get their priority back.
pub fn step_back(env: Option<&Env>) {
    let ours: Vec<u32> = process_list(env).into_iter().map(|p| p.0).chain([std::process::id()]).collect();
    for (pid, was) in LOWERED.take() {
        if ours.contains(&pid) {
            unsafe {
                let Ok(h) = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { continue };
                if GetPriorityClass(h) == BELOW_NORMAL_PRIORITY_CLASS.0 {
                    let _ = SetPriorityClass(h, PROCESS_CREATION_FLAGS(was));
                }
                let _ = CloseHandle(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mengenali_game() {
        let list = vec!["C:\\Games\\GTAIV.exe".to_string(), "C:\\R\\RobloxStudioBeta.exe".into()];
        assert!(is_game("c:\\games\\gtaiv.exe", &list, false));
        assert!(is_game("D:\\Steam\\steamapps\\common\\Warframe\\Warframe.x64.exe", &[], false));
        assert!(is_game("C:\\X\\version-1\\RobloxPlayerBeta.exe", &[], false));
        assert!(is_game("C:\\baru\\game.exe", &[], true));
        assert!(!is_game("C:\\baru\\game.exe", &[], false));
        assert!(!is_game("C:\\R\\RobloxStudioBeta.exe", &list, false), "Studio is a work tool");
        assert!(!is_game("C:\\Program Files\\VideoLAN\\VLC\\vlc.exe", &[], true));
        assert!(!is_game("", &list, true));
    }

    #[test]
    fn dinyalakan_sendiri() {
        assert!(!on());
        toggle();
        assert!(on() && poll(false) && name().is_empty());
        toggle();
        assert!(!on());
    }
}

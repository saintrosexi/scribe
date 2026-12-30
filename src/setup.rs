//! Установка, удаление, автозапуск. Файл SCRIBE-Setup.exe и есть сама программа.
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, w};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const UNINSTALL: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Scribe");
const NAME: PCWSTR = w!("Scribe");

pub fn message(text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("SCRIBE"), flags | MB_SETFOREGROUND) }
}

/// Один экземпляр на пользователя. События просят уже запущенный показаться или закрыться.
pub struct Single {
    show: HANDLE,
    quit: HANDLE,
}
unsafe impl Send for Single {}

pub enum Ask {
    Show,
    Quit,
}

impl Single {
    pub fn first() -> Option<Single> {
        unsafe {
            CreateMutexW(None, false, w!("Local\\ScribeRunning")).ok()?;
            let taken = GetLastError() == ERROR_ALREADY_EXISTS;
            let show = CreateEventW(None, false, false, w!("Local\\ScribeShow")).ok()?;
            let quit = CreateEventW(None, false, false, w!("Local\\ScribeQuit")).ok()?;
            if taken {
                let _ = SetEvent(show);
                return None;
            }
            Some(Single { show, quit })
        }
    }

    pub fn wait(&self) -> Ask {
        let r = unsafe { WaitForMultipleObjects(&[self.show, self.quit], false, INFINITE) };
        if r == WAIT_OBJECT_0 { Ask::Show } else { Ask::Quit }
    }
}

fn close_running() -> Result<(), String> {
    let running = || unsafe {
        OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\ScribeRunning")).map(|h| CloseHandle(h)).is_ok()
    };
    let t0 = Instant::now();
    while running() {
        unsafe {
            if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\ScribeQuit")) {
                let _ = SetEvent(e);
                let _ = CloseHandle(e);
            }
        }
        if t0.elapsed() > Duration::from_secs(15) {
            return Err("SCRIBE ещё запущен. Закрой его в значке у часов и попробуй снова.".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

fn install_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("нет LOCALAPPDATA")).join("Programs").join("Scribe")
}

fn set_text(key: PCWSTR, name: PCWSTR, value: &str) -> windows::core::Result<()> {
    let v: Vec<u16> = value.encode_utf16().chain([0]).collect();
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2).ok() }
}

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None).is_ok() }
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        set_text(RUN, NAME, &format!("\"{}\" --background", exe.display())).map_err(|e| e.message())
    } else {
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
        Ok(())
    }
}

fn shortcuts() -> Vec<PathBuf> {
    [FOLDERID_Programs, FOLDERID_Desktop]
        .iter()
        .filter_map(|id| unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as _));
            Some(PathBuf::from(s?).join("SCRIBE.lnk"))
        })
        .collect()
}

/// Убрать первую сборку этой же программы: она называлась «Говорун» и ловит ту же клавишу.
fn remove_old_name() {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return };
    let dir = local.join("Programs").join("Govorun");
    let t0 = Instant::now();
    // просим закрыться; пока программа жива, её файл не удалить
    while dir.join("Govorun.exe").exists() && t0.elapsed() < Duration::from_secs(10) {
        unsafe {
            if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\GovorunQuit")) {
                let _ = SetEvent(e);
                let _ = CloseHandle(e);
            }
        }
        std::thread::sleep(Duration::from_millis(200));
        let _ = std::fs::remove_file(dir.join("Govorun.exe"));
    }
    let _ = std::fs::remove_dir(&dir);
    for p in shortcuts() {
        let _ = std::fs::remove_file(p.with_file_name("Говорун.lnk"));
    }
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Govorun"));
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Govorun"));
    }
    // записи человека переносим, остальное там только служебное
    let old = local.join("Govorun");
    let to = crate::store::records_dir();
    if old.join("records").is_dir() {
        let _ = std::fs::create_dir_all(to.parent().unwrap());
        if to.exists() || std::fs::rename(old.join("records"), &to).is_err() {
            return;
        }
    }
    let _ = std::fs::remove_dir_all(old);
}

pub fn install() -> Result<PathBuf, String> {
    close_running()?;
    remove_old_name();
    let dir = install_dir();
    let exe = dir.join("SCRIBE.exe");
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // только что закрытая программа отпускает свой файл не мгновенно
    let mut tries = 0;
    while let Err(e) = std::fs::copy(&me, &exe) {
        tries += 1;
        if tries == 20 {
            return Err(format!("Не удалось записать {}: {e}", exe.display()));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let make = || -> windows::core::Result<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(exe.as_os_str()))?;
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
            link.SetDescription(w!("Голосовой ввод без интернета"))?;
            for p in shortcuts() {
                link.cast::<IPersistFile>()?.Save(&HSTRING::from(p.as_os_str()), true)?;
            }
        }
        set_text(UNINSTALL, w!("DisplayName"), "SCRIBE")?;
        set_text(UNINSTALL, w!("DisplayVersion"), env!("CARGO_PKG_VERSION"))?;
        set_text(UNINSTALL, w!("DisplayIcon"), &exe.display().to_string())?;
        set_text(UNINSTALL, w!("InstallLocation"), &dir.display().to_string())?;
        set_text(UNINSTALL, w!("UninstallString"), &format!("\"{}\" --uninstall", exe.display()))
    };
    make().map_err(|e| e.message())?;
    Ok(exe)
}

pub fn uninstall() {
    if message("Удалить SCRIBE с компьютера?", MB_YESNO | MB_ICONQUESTION) != IDYES {
        return;
    }
    if let Err(e) = close_running() {
        message(&e, MB_ICONERROR);
        return;
    }
    let data = crate::store::data_dir();
    let wipe = data.exists() && message("Удалить и сохранённые записи с настройками?", MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES;
    if wipe {
        let _ = std::fs::remove_dir_all(&data);
    }
    let _ = set_autostart(false);
    for p in shortcuts() {
        let _ = std::fs::remove_file(p);
    }
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL);
    }
    message("SCRIBE удалена.", MB_ICONINFORMATION);
    // работающий exe нельзя удалить: это сделает cmd через пару секунд
    use std::os::windows::process::CommandExt;
    let exe = install_dir().join("SCRIBE.exe");
    let _ = std::process::Command::new("cmd")
        .raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & del /q \"{}\" & rmdir \"{}\"", exe.display(), install_dir().display()))
        .current_dir(std::env::temp_dir())
        .creation_flags(0x0800_0000) // без чёрного окна
        .spawn();
}

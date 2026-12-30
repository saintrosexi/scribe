//! Куда вставить текст и как его напечатать. Буфер обмена не трогаем.
use crate::hotkey::down;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Interface;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    /// Курсор стоит в поле ввода.
    Field,
    /// Программа не говорит, где курсор: печатаем и на всякий случай показываем окошко.
    Unknown,
    /// Поля ввода нет: только окошко.
    None,
}

fn class_of(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n as usize])
}

fn elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let (mut e, mut n) = (TOKEN_ELEVATION::default(), 0);
        let r = GetTokenInformation(token, TokenElevation, Some(&mut e as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut n);
        let _ = CloseHandle(token);
        r.ok().map(|_| e.TokenIsElevated != 0)
    }
}

/// В окна, запущенные от администратора, Windows печатать не даёт.
fn out_of_reach(h: HWND) -> bool {
    unsafe {
        if elevated(GetCurrentProcess()) == Some(true) {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return true };
        let e = elevated(p);
        let _ = CloseHandle(p);
        e != Some(false)
    }
}

fn ask_uia() -> windows::core::Result<Target> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        ui.SetConnectionTimeout(700)?;
        ui.SetTransactionTimeout(700)?;
        let el = ui.GetFocusedElement()?;
        let kind = el.CurrentControlType()?;
        let value = el.GetCurrentPattern(UIA_ValuePatternId).and_then(|p| p.cast::<IUIAutomationValuePattern>());
        let read_only = value.and_then(|v| v.CurrentIsReadOnly()).ok().map(|b| b.as_bool());
        Ok(classify(kind, read_only, &el.CurrentClassName()?.to_string()))
    }
}

fn classify(kind: UIA_CONTROLTYPE_ID, read_only: Option<bool>, class: &str) -> Target {
    #[allow(non_upper_case_globals)]
    match kind {
        _ if class == "TermControl" => Target::Field, // Терминал Windows
        UIA_EditControlTypeId | UIA_DocumentControlTypeId if read_only == Some(true) => Target::None,
        UIA_EditControlTypeId | UIA_DocumentControlTypeId => Target::Field,
        UIA_ButtonControlTypeId | UIA_ListControlTypeId | UIA_ListItemControlTypeId | UIA_TreeControlTypeId
        | UIA_TreeItemControlTypeId | UIA_MenuItemControlTypeId | UIA_TabItemControlTypeId | UIA_HyperlinkControlTypeId
        | UIA_ImageControlTypeId | UIA_CheckBoxControlTypeId | UIA_RadioButtonControlTypeId | UIA_SliderControlTypeId => Target::None,
        _ if read_only == Some(false) => Target::Field, // contenteditable, таблицы, выпадающие списки
        _ => Target::Unknown,
    }
}

pub fn target() -> Target {
    unsafe {
        let top = GetForegroundWindow();
        if top.is_invalid() || out_of_reach(top) {
            return Target::None;
        }
        match class_of(top).as_str() {
            "Progman" | "WorkerW" | "Shell_TrayWnd" => return Target::None, // рабочий стол и панель задач
            "ConsoleWindowClass" => return Target::Field,
            _ => {}
        }
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let caret = GetGUIThreadInfo(GetWindowThreadProcessId(top, None), &mut g).is_ok() && !g.hwndCaret.is_invalid();
        match ask_uia() {
            Ok(Target::Unknown) | Err(_) if caret => Target::Field,
            Ok(t) => t,
            Err(_) => Target::Unknown,
        }
    }
}

fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

/// (клавиша, отпустить?)
pub fn send_keys(keys: &[(VIRTUAL_KEY, bool)]) {
    let v: Vec<INPUT> =
        keys.iter().map(|&(k, up)| key(k, 0, if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) })).collect();
    unsafe { SendInput(&v, size_of::<INPUT>() as i32) };
}

/// Напечатать текст в активное окно. false: Windows не приняла ввод.
pub fn type_text(text: &str) -> bool {
    // с зажатым Ctrl или Win буквы стали бы командами
    let t0 = Instant::now();
    while [VK_CONTROL, VK_LWIN, VK_RWIN, VK_MENU, VK_SHIFT].iter().any(|&k| down(k)) {
        if t0.elapsed() > Duration::from_secs(3) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut at = 0;
    while at < units.len() {
        let mut end = (at + 40).min(units.len());
        if end < units.len() && (0xDC00..0xE000).contains(&units[end]) {
            end += 1; // не резать пару, кодирующую один символ
        }
        let v: Vec<INPUT> = units[at..end]
            .iter()
            .flat_map(|&u| [key(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE), key(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)])
            .collect();
        if unsafe { SendInput(&v, size_of::<INPUT>() as i32) } as usize != v.len() {
            return false;
        }
        at = end;
        std::thread::sleep(Duration::from_millis(4));
    }
    true
}

pub fn copy(text: &str) -> windows::core::Result<()> {
    let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        // буфер может на миг держать другая программа
        let mut tries = 0;
        while let Err(e) = OpenClipboard(None) {
            tries += 1;
            if tries == 20 {
                return Err(e);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let put = || -> windows::core::Result<()> {
            EmptyClipboard()?;
            let mem = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2)?;
            let p = GlobalLock(mem) as *mut u16;
            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
            let _ = GlobalUnlock(mem);
            SetClipboardData(13, Some(HANDLE(mem.0)))?; // CF_UNICODETEXT
            Ok(())
        };
        let r = put();
        let _ = CloseClipboard();
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_and_not_fields() {
        assert_eq!(classify(UIA_EditControlTypeId, Some(false), ""), Target::Field);
        assert_eq!(classify(UIA_DocumentControlTypeId, None, ""), Target::Field);
        assert_eq!(classify(UIA_DocumentControlTypeId, Some(true), ""), Target::None); // просто открытая страница
        assert_eq!(classify(UIA_GroupControlTypeId, Some(false), ""), Target::Field);
        assert_eq!(classify(UIA_ListItemControlTypeId, None, ""), Target::None);
        assert_eq!(classify(UIA_PaneControlTypeId, None, ""), Target::Unknown);
        assert_eq!(classify(UIA_TextControlTypeId, None, "TermControl"), Target::Field);
    }
}

//! Горячие клавиши. Диктовка: держишь, говоришь, отпускаешь; двойное нажатие включает запись до следующего.
//! Созвон: нажал, запись пошла; нажал ещё раз, закончилась. Клавиши человек выбирает сам, просто нажав их.
use crate::core::DICTATING;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, MSG, PM_REMOVE, PeekMessageW, SetWindowsHookExW, WH_KEYBOARD_LL, WM_KEYUP, WM_SYSKEYUP,
};

/// Быстрее этого нажатие считается щелчком, и столько же ждём второго.
const TAP: Duration = Duration::from_millis(350);
/// Столько держат клавишу, прежде чем пойдёт запись: щелчок по Caps Lock её не будит.
const HOLD: Duration = Duration::from_millis(150);
const CAPS: u16 = 0x14;
const OURS: usize = 0x5C41BE; // метка: это Caps Lock нажали мы сами
const MASK: VIRTUAL_KEY = VIRTUAL_KEY(0xE8); // ничему не назначена

/// Сочетания: диктовка и созвон. Числа: коды клавиш Windows.
static KEYS: Mutex<[Vec<u16>; 2]> = Mutex::new([Vec::new(), Vec::new()]);
static VERSION: AtomicU32 = AtomicU32::new(0);
/// 0: обычная работа, 1 и 2: ждём, какую клавишу нажмут для диктовки или созвона.
static CAPTURE: AtomicU8 = AtomicU8::new(0);
/// Caps Lock выбран для диктовки или созвона.
static CAPS_OURS: AtomicBool = AtomicBool::new(false);
/// Caps Lock сейчас внизу. Windows о нём не знает, поэтому помним сами.
static CAPS_DOWN: AtomicBool = AtomicBool::new(false);

const MODS: [(&str, &str, u16); 4] = [("ctrl", "Ctrl", 0x11), ("alt", "Alt", 0x12), ("shift", "Shift", 0x10), ("win", "Win", 0x5B)];

#[derive(Clone, PartialEq, Debug)]
pub enum Hot {
    Start,
    /// Начали двойным нажатием: запись идёт сама.
    StartTwice,
    Stop,
    Cancel,
    Call,
    /// Одиночный щелчок: диктовка его не берёт.
    Tap,
    /// Для чего выбирали (dict | call) и что нажали; None: передумали.
    Captured(&'static str, Option<Result<String, String>>),
}

/// "ctrl+win", "ctrl+alt+vk52", "vka3" → коды клавиш.
fn parse(spec: &str) -> Vec<u16> {
    spec.split('+')
        .filter_map(|t| match MODS.iter().find(|m| m.0 == t) {
            Some(m) => Some(m.2),
            None => u16::from_str_radix(t.strip_prefix("vk")?, 16).ok().filter(|v| (1..0xFF).contains(v)),
        })
        .collect()
}

pub fn set(dictation: &str, call: &str) {
    let keys = [parse(dictation), parse(call)];
    CAPS_OURS.store(keys.iter().any(|k| k[..] == [CAPS]), Ordering::SeqCst);
    *KEYS.lock().unwrap() = keys;
    VERSION.fetch_add(1, Ordering::SeqCst);
}

pub fn capture(which: &str) {
    CAPTURE.store(match which { "dict" => 1, "call" => 2, _ => 0 }, Ordering::SeqCst);
}

pub fn label(spec: &str) -> String {
    parse(spec).into_iter().map(name).collect::<Vec<_>>().join(" + ")
}

fn name(vk: u16) -> String {
    if let Some(m) = MODS.iter().find(|m| m.2 == vk) {
        return m.1.into();
    }
    match vk {
        0xA1 => "правый Shift".into(),
        0xA3 => "правый Ctrl".into(),
        0xA5 => "правый Alt".into(),
        0x05 => "кнопка мыши 4".into(),
        0x06 => "кнопка мыши 5".into(),
        0x13 => "Pause".into(),
        CAPS => "Caps Lock".into(),
        0x20 => "пробел".into(),
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => {
            let mut b = [0u16; 32];
            let n = unsafe {
                let scan = MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC_EX);
                let ext = (scan >> 8 != 0 || (0x21..=0x2E).contains(&vk)) as u32;
                GetKeyNameTextW(((scan & 0xFF) << 16 | ext << 24) as i32, &mut b)
            };
            if n > 0 { String::from_utf16_lossy(&b[..n as usize]) } else { format!("клавиша {vk:X}") }
        }
    }
}

pub fn down(vk: VIRTUAL_KEY) -> bool {
    (vk == VK_CAPITAL && CAPS_DOWN.load(Ordering::SeqCst)) || unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}

/// Все коды, под которыми Windows видит эту клавишу: Ctrl нажимается сразу и как «Ctrl», и как «левый Ctrl».
fn twins(vk: u16) -> &'static [u16] {
    match vk {
        0x10 => &[0x10, 0xA0, 0xA1],
        0x11 => &[0x11, 0xA2, 0xA3],
        0x12 => &[0x12, 0xA4, 0xA5],
        0x5B => &[0x5B, 0x5C],
        0xA1 => &[0x10, 0xA1],
        0xA3 => &[0x11, 0xA3],
        0xA5 => &[0x12, 0xA5, 0x11, 0xA2], // правый Alt бывает AltGr: к нему Windows добавляет левый Ctrl
        _ => &[],
    }
}

fn is_mod(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

fn held(keys: &[u16]) -> bool {
    !keys.is_empty() && keys.iter().all(|&k| down(VIRTUAL_KEY(k)) || (k == 0x5B && down(VK_RWIN)))
}

/// Нажато ли что-то лишнее (например, Ctrl+Win+стрелка переключает рабочие столы).
fn other_key(own: &[u16]) -> bool {
    (0x08..=0xFEu16).any(|k| k != MASK.0 && !own.iter().any(|&o| o == k || twins(o).contains(&k)) && down(VIRTUAL_KEY(k)))
}

/// Что нажали → запись сочетания или почему оно не подходит.
fn spec_of(seen: &[u16]) -> Result<String, String> {
    let sided: Vec<u16> = seen.iter().copied().filter(|&k| matches!(k, 0x5B | 0x5C | 0xA0..=0xA5)).collect();
    let mut plain: Vec<u16> = seen.iter().copied().filter(|&k| !is_mod(k)).collect();
    plain.sort();
    let altgr = sided.contains(&0xA5) && sided.iter().all(|k| matches!(k, 0xA2 | 0xA5));
    if plain.is_empty() && (sided.len() == 1 || altgr) {
        let k = if altgr { 0xA5 } else { sided[0] };
        return match k {
            0xA1 | 0xA3 | 0xA5 => Ok(format!("vk{k:x}")),
            _ => Err("Одна левая клавиша нужна для обычных дел. Возьми правую или сочетание".into()),
        };
    }
    if plain.len() > 1 {
        return Err("Слишком много клавиш. Хватит Ctrl, Alt, Shift или Win и ещё одной".into());
    }
    let mods: Vec<&str> = MODS.iter().filter(|m| sided.iter().any(|k| twins(m.2).contains(k))).map(|m| m.0).collect();
    let alone = |k: u16| matches!(k, 0x05 | 0x06 | 0x13 | CAPS | 0x2D | 0x91 | 0x70..=0x87);
    match plain.first() {
        Some(&k) if mods.iter().all(|&m| m == "shift") && !alone(k) => Err("Этой клавишей печатают. Добавь к ней Ctrl, Alt или Win".into()),
        Some(&k) => Ok(mods.iter().map(|m| m.to_string()).chain([format!("vk{k:x}")]).collect::<Vec<_>>().join("+")),
        None => Ok(mods.join("+")),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Idle,
    Press(Instant),        // нажали, но это может быть и просто щелчок
    Held(Instant),         // держат, запись идёт
    Tapped(Instant, bool), // щёлкнули, ждём второго щелчка; true: запись уже началась
    Second,                // второй щелчок, клавиша ещё внизу
    Latched,               // запись идёт сама
    WaitUp,                // дождаться, пока клавишу отпустят
}

/// Один шаг: что с клавишей сейчас → что делать.
fn step(st: State, held: bool, other: bool, esc: bool, active: bool, now: Instant) -> (State, Option<Hot>) {
    match st {
        State::Idle if held && active => (State::WaitUp, Some(Hot::Stop)), // начали кнопкой в окне
        State::Idle if held && !other => (State::Press(now), None),
        State::Idle if held => (State::WaitUp, None),
        State::Idle if esc && active => (State::Idle, Some(Hot::Cancel)),
        State::Press(_) if other => (State::WaitUp, None),
        State::Press(_) if !held => (State::Tapped(now, false), None),
        State::Press(since) if now - since >= HOLD => (State::Held(since), Some(Hot::Start)),
        State::Held(_) if other => (State::WaitUp, Some(Hot::Cancel)),
        State::Held(_) if esc => (State::WaitUp, Some(Hot::Cancel)),
        State::Held(since) if !held && now - since < TAP => (State::Tapped(now, true), None),
        State::Held(_) if !held => (State::Idle, Some(Hot::Stop)),
        State::Tapped(_, on) if held && !other => (State::Second, (!on).then_some(Hot::StartTwice)),
        State::Tapped(at, on) if now - at >= TAP => (State::Idle, Some(if on { Hot::Cancel } else { Hot::Tap })),
        State::Second if !held => (State::Latched, None),
        State::Latched if !active => (State::Idle, None),
        State::Latched if esc => (State::Idle, Some(Hot::Cancel)),
        State::Latched if held => (State::WaitUp, Some(Hot::Stop)),
        State::WaitUp if !held => (State::Idle, None),
        _ => (st, None),
    }
}

/// Caps Lock забираем себе целиком: иначе каждая диктовка включала бы большие буквы.
/// Все остальные клавиши проходят мимо, программа их не читает и не запоминает.
extern "system" fn caps_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
            if k.vkCode == CAPS as u32 && k.dwExtraInfo != OURS {
                let up = matches!(wp.0 as u32, WM_KEYUP | WM_SYSKEYUP);
                // отпускание пропускаем вместе с нажатием, иначе клавиша «залипнет»
                let take = if up { CAPS_DOWN.load(Ordering::SeqCst) } else { CAPS_OURS.load(Ordering::SeqCst) || CAPTURE.load(Ordering::SeqCst) != 0 };
                if take {
                    CAPS_DOWN.store(!up, Ordering::SeqCst);
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

/// Обычный Caps Lock: одиночный щелчок по нему переключает большие буквы, как всегда.
fn toggle_caps() {
    let k = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VK_CAPITAL, wScan: 0x3A, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: OURS },
        },
    };
    unsafe { SendInput(&[k(false), k(true)], size_of::<INPUT>() as i32) };
}

/// Сочетания с обычной клавишей забираем себе, чтобы буква не напечаталась в чужом окне.
fn claim(keys: &[Vec<u16>; 2]) {
    for (i, k) in keys.iter().enumerate() {
        let _ = unsafe { UnregisterHotKey(None, i as i32 + 1) };
        let Some(&main) = k.iter().find(|&&v| !is_mod(v) && v > 6) else { continue };
        if k[..] == [CAPS] {
            continue; // его ловит caps_hook
        }
        let mut m = MOD_NOREPEAT;
        for (v, f) in [(0x10, MOD_SHIFT), (0x11, MOD_CONTROL), (0x12, MOD_ALT), (0x5B, MOD_WIN)] {
            if k.contains(&v) {
                m |= f;
            }
        }
        let _ = unsafe { RegisterHotKey(None, i as i32 + 1, m, main as u32) };
    }
}

pub fn spawn(send: impl Fn(Hot) + Send + 'static) {
    std::thread::spawn(|| unsafe {
        if SetWindowsHookExW(WH_KEYBOARD_LL, Some(caps_hook), None, 0).is_ok() {
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {}
        }
    });
    std::thread::spawn(move || {
        let (mut st, mut call_was, mut version) = (State::Idle, true, u32::MAX);
        let mut keys = [Vec::new(), Vec::new()];
        let mut seen: Vec<u16> = Vec::new();
        let mut settle = false; // после выбора ждём, пока всё отпустят
        loop {
            std::thread::sleep(Duration::from_millis(8));
            let mut m = MSG::default();
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {}
            let v = VERSION.load(Ordering::SeqCst);
            let cap = CAPTURE.load(Ordering::SeqCst);
            if v != version {
                version = v;
                keys = KEYS.lock().unwrap().clone();
                claim(&keys);
            }
            if cap != 0 {
                let now: Vec<u16> = (0x05..=0xFEu16)
                    .filter(|&k| !matches!(k, 0x07 | 0x10..=0x12) && k != MASK.0 && down(VIRTUAL_KEY(k)))
                    .collect();
                if now.iter().any(|k| matches!(k, 0x5B | 0x5C)) && !seen.iter().any(|k| matches!(k, 0x5B | 0x5C)) {
                    crate::insert::send_keys(&[(MASK, false), (MASK, true)]);
                }
                for &k in &now {
                    if !seen.contains(&k) {
                        seen.push(k);
                    }
                }
                if now.is_empty() && !seen.is_empty() {
                    let got = if seen == [VK_ESCAPE.0] { None } else { Some(spec_of(&seen)) };
                    seen.clear();
                    CAPTURE.store(0, Ordering::SeqCst);
                    settle = true;
                    send(Hot::Captured(if cap == 1 { "dict" } else { "call" }, got));
                }
                continue;
            }
            seen.clear();
            let (on, call) = (held(&keys[0]), held(&keys[1]));
            if settle {
                settle = on || call;
                call_was = true;
                continue;
            }
            if call && !call_was && !other_key(&keys[1]) {
                send(Hot::Call);
            }
            call_was = call;
            let other = on && keys[0].iter().all(|&k| is_mod(k)) && other_key(&keys[0]);
            let (next, act) = step(st, on, other, down(VK_ESCAPE), DICTATING.load(Ordering::SeqCst), Instant::now());
            let fresh = next != st && on;
            st = next;
            if fresh || act.is_some() {
                if keys[0].contains(&0x5B) || keys[0].contains(&0xA5) {
                    // иначе Windows откроет «Пуск» или меню окна, когда клавишу отпустят
                    crate::insert::send_keys(&[(MASK, false), (MASK, true)]);
                }
            }
            if act == Some(Hot::Tap) {
                if keys[0][..] == [CAPS] {
                    toggle_caps();
                }
            } else if let Some(a) = act {
                if matches!(a, Hot::Start | Hot::StartTwice) {
                    DICTATING.store(true, Ordering::SeqCst);
                }
                send(a);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (мс, клавиша, другая клавиша, Esc) → действия
    fn play(steps: &[(u64, bool, bool, bool)]) -> Vec<Hot> {
        let t0 = Instant::now();
        let (mut st, mut active, mut acts) = (State::Idle, false, Vec::new());
        for &(ms, held, other, esc) in steps {
            let (n, a) = step(st, held, other, esc, active, t0 + Duration::from_millis(ms));
            st = n;
            if let Some(a) = a {
                active = matches!(a, Hot::Start | Hot::StartTwice);
                acts.push(a);
            }
        }
        acts
    }

    #[test]
    fn hold_tap_cancel() {
        use Hot::*;
        let (up, dn) = (false, true);
        let k = |ms, held| (ms, held, false, false);
        // держал и отпустил
        assert_eq!(play(&[k(0, dn), k(160, dn), k(2000, up)]), [Start, Stop]);
        // одиночный щелчок запись не включает
        assert_eq!(play(&[k(0, dn), k(80, up), k(300, up), k(500, up), k(900, up)]), [Tap]);
        // двойной: запись идёт сама, следующее нажатие её заканчивает
        let twice = [k(0, dn), k(80, up), k(200, dn), k(280, up), k(5000, up)];
        assert_eq!(play(&twice), [StartTwice]);
        assert_eq!(play(&[&twice[..], &[k(6000, dn), k(6100, up), k(6500, up)]].concat()), [StartTwice, Stop]);
        // двойной помедленнее: первый щелчок уже успел начать запись
        assert_eq!(play(&[k(0, dn), k(170, dn), k(220, up), k(400, dn), k(500, up), k(5000, up)]), [Start]);
        assert_eq!(play(&[k(0, dn), k(170, dn), k(220, up), k(600, up)]), [Start, Cancel]);
        // Ctrl+Win+стрелка и Esc
        assert_eq!(play(&[k(0, dn), (50, dn, true, false), k(90, dn), k(200, up)]), []);
        assert_eq!(play(&[k(0, dn), k(160, dn), (300, dn, true, false), k(400, up)]), [Start, Cancel]);
        assert_eq!(play(&[&twice[..], &[(5500, up, false, true)]].concat()), [StartTwice, Cancel]);
    }

    #[test]
    fn chosen_keys() {
        assert_eq!(spec_of(&[0xA2, 0x5B]).unwrap(), "ctrl+win");
        assert_eq!(spec_of(&[0xA3]).unwrap(), "vka3");
        assert_eq!(spec_of(&[0xA2, 0xA5]).unwrap(), "vka5"); // AltGr
        assert_eq!(spec_of(&[0xA2, 0xA4, 0x52]).unwrap(), "ctrl+alt+vk52");
        assert_eq!(spec_of(&[0x77]).unwrap(), "vk77");
        for bad in [&[0x52][..], &[0xA0, 0x52], &[0xA2], &[0xA2, 0x52, 0x53]] {
            assert!(spec_of(bad).is_err(), "{bad:?}");
        }
        assert_eq!(parse("ctrl+alt+vk52"), [0x11, 0x12, 0x52]);
        assert_eq!(label("ctrl+alt+vk52"), "Ctrl + Alt + R");
        assert_eq!(label("vk77"), "F8");
        assert_eq!(spec_of(&[CAPS]).unwrap(), "vk14");
        assert_eq!(label("vk14"), "Caps Lock");
    }
}

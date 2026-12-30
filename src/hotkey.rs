//! Горячие клавиши. Диктовка: держишь, говоришь, отпускаешь; короткое нажатие включает запись до следующего.
//! Созвон: нажал, запись пошла; нажал ещё раз, закончилась. Клавиши человек выбирает сам, просто нажав их.
use crate::core::DICTATING;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_REMOVE, PeekMessageW};

const TAP: Duration = Duration::from_millis(350);
const MASK: VIRTUAL_KEY = VIRTUAL_KEY(0xE8); // ничему не назначена

/// Сочетания: диктовка и созвон. Числа: коды клавиш Windows.
static KEYS: Mutex<[Vec<u16>; 2]> = Mutex::new([Vec::new(), Vec::new()]);
static VERSION: AtomicU32 = AtomicU32::new(0);
/// 0: обычная работа, 1 и 2: ждём, какую клавишу нажмут для диктовки или созвона.
static CAPTURE: AtomicU8 = AtomicU8::new(0);

const MODS: [(&str, &str, u16); 4] = [("ctrl", "Ctrl", 0x11), ("alt", "Alt", 0x12), ("shift", "Shift", 0x10), ("win", "Win", 0x5B)];

#[derive(Clone, PartialEq, Debug)]
pub enum Hot {
    Start,
    Stop,
    Cancel,
    Call,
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
    *KEYS.lock().unwrap() = [parse(dictation), parse(call)];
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
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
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
    let alone = |k: u16| matches!(k, 0x05 | 0x06 | 0x13 | 0x2D | 0x91 | 0x70..=0x87);
    match plain.first() {
        Some(&k) if mods.iter().all(|&m| m == "shift") && !alone(k) => Err("Этой клавишей печатают. Добавь к ней Ctrl, Alt или Win".into()),
        Some(&k) => Ok(mods.iter().map(|m| m.to_string()).chain([format!("vk{k:x}")]).collect::<Vec<_>>().join("+")),
        None => Ok(mods.join("+")),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Idle,
    Held(Instant),
    Latched,
    WaitUp, // дождаться, пока клавишу отпустят
}

/// Один шаг: что с клавишей сейчас → что делать.
fn step(st: State, held: bool, other: bool, esc: bool, active: bool, now: Instant) -> (State, Option<Hot>) {
    match st {
        State::Idle if held && active => (State::WaitUp, Some(Hot::Stop)), // начали кнопкой в окне
        State::Idle if held && !other => (State::Held(now), Some(Hot::Start)),
        State::Idle if held => (State::WaitUp, None),
        State::Idle if esc && active => (State::Idle, Some(Hot::Cancel)),
        State::Held(_) if other => (State::WaitUp, Some(Hot::Cancel)),
        State::Held(since) if !held && now - since < TAP => (State::Latched, None),
        State::Held(_) if !held => (State::Idle, Some(Hot::Stop)),
        State::Latched if !active => (State::Idle, None),
        State::Latched if esc => (State::Idle, Some(Hot::Cancel)),
        State::Latched if held => (State::WaitUp, Some(Hot::Stop)),
        State::WaitUp if !held => (State::Idle, None),
        _ => (st, None),
    }
}

/// Сочетания с обычной клавишей забираем себе, чтобы буква не напечаталась в чужом окне.
fn claim(keys: &[Vec<u16>; 2]) {
    for (i, k) in keys.iter().enumerate() {
        let _ = unsafe { UnregisterHotKey(None, i as i32 + 1) };
        let Some(&main) = k.iter().find(|&&v| !is_mod(v) && v > 6) else { continue };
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
            st = next;
            if let Some(a) = act {
                if a == Hot::Start {
                    DICTATING.store(true, Ordering::SeqCst);
                }
                if keys[0].contains(&0x5B) || keys[0].contains(&0xA5) {
                    // иначе Windows откроет «Пуск» или меню окна, когда клавишу отпустят
                    crate::insert::send_keys(&[(MASK, false), (MASK, true)]);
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
                active = a == Hot::Start;
                acts.push(a);
            }
        }
        acts
    }

    #[test]
    fn hold_tap_cancel() {
        use Hot::*;
        let (up, dn) = (false, true);
        assert_eq!(play(&[(0, dn, false, false), (900, dn, false, false), (2000, up, false, false)]), [Start, Stop]);
        // короткое нажатие: запись идёт, пока не нажмут ещё раз
        assert_eq!(play(&[(0, dn, false, false), (100, up, false, false), (5000, up, false, false)]), [Start]);
        assert_eq!(
            play(&[(0, dn, false, false), (100, up, false, false), (5000, dn, false, false), (5100, up, false, false), (5200, up, false, false)]),
            [Start, Stop]
        );
        // Ctrl+Win+стрелка и Esc
        assert_eq!(play(&[(0, dn, false, false), (50, dn, true, false), (90, dn, false, false), (200, up, false, false)]), [Start, Cancel]);
        assert_eq!(play(&[(0, dn, false, false), (100, up, false, false), (900, up, false, true)]), [Start, Cancel]);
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
    }
}

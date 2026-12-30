//! Горячая клавиша: держишь, говоришь, отпускаешь. Короткое нажатие включает запись до следующего нажатия.
use crate::core::DICTATING;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

static KEY: AtomicU8 = AtomicU8::new(0);
const TAP: Duration = Duration::from_millis(350);
const MASK: VIRTUAL_KEY = VIRTUAL_KEY(0xE8); // ничему не назначена

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hot {
    Start,
    Stop,
    Cancel,
}

pub fn set(name: &str) {
    KEY.store(match name { "right_ctrl" => 1, "f8" => 2, "f9" => 3, _ => 0 }, Ordering::Relaxed);
}

pub fn label(name: &str) -> &'static str {
    match name { "right_ctrl" => "правый Ctrl", "f8" => "F8", "f9" => "F9", _ => "Ctrl + Win" }
}

pub fn down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}

/// Нажато ли что-то кроме Ctrl и Win (например, Ctrl+Win+стрелка переключает рабочие столы).
fn other_key() -> bool {
    (0x08..=0xFEu16).any(|k| {
        let own = [VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_LWIN, VK_RWIN, MASK].contains(&VIRTUAL_KEY(k));
        !own && down(VIRTUAL_KEY(k))
    })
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

pub fn spawn(send: impl Fn(Hot) + Send + 'static) {
    std::thread::spawn(move || {
        let mut st = State::Idle;
        loop {
            std::thread::sleep(Duration::from_millis(8));
            let key = KEY.load(Ordering::Relaxed);
            let held = match key {
                1 => down(VK_RCONTROL),
                2 => down(VK_F8),
                3 => down(VK_F9),
                _ => down(VK_CONTROL) && (down(VK_LWIN) || down(VK_RWIN)),
            };
            let other = held && key <= 1 && other_key();
            let (next, act) = step(st, held, other, down(VK_ESCAPE), DICTATING.load(Ordering::SeqCst), Instant::now());
            st = next;
            if let Some(a) = act {
                if a == Hot::Start {
                    DICTATING.store(true, Ordering::SeqCst);
                }
                if key == 0 {
                    // иначе Windows откроет «Пуск», когда отпустят Win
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
}

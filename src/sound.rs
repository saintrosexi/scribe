//! Звук катаны: достали, достали двойным нажатием, убрали.
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::core::PCWSTR;

#[derive(Clone, Copy)]
pub enum Move {
    Draw,
    Twice,
    Sheath,
}

pub fn play(set: &str, what: Move) {
    use Move::*;
    let wav: &'static [u8] = match (set, what) {
        ("1", Draw) => include_bytes!("../assets/sounds/draw1.wav"),
        ("1", Twice) => include_bytes!("../assets/sounds/twice1.wav"),
        ("1", Sheath) => include_bytes!("../assets/sounds/sheath1.wav"),
        ("2", Draw) => include_bytes!("../assets/sounds/draw2.wav"),
        ("2", Twice) => include_bytes!("../assets/sounds/twice2.wav"),
        ("2", Sheath) => include_bytes!("../assets/sounds/sheath2.wav"),
        _ => return,
    };
    // память статическая: Windows может играть её и после возврата
    unsafe {
        let _ = PlaySoundW(PCWSTR(wav.as_ptr() as _), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

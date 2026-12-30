//! Звук катаны: достали, убрали.
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::core::PCWSTR;

pub fn play(set: &str, draw: bool) {
    let wav: &'static [u8] = match (set, draw) {
        ("1", true) => include_bytes!("../assets/sounds/draw1.wav"),
        ("1", false) => include_bytes!("../assets/sounds/sheath1.wav"),
        ("2", true) => include_bytes!("../assets/sounds/draw2.wav"),
        ("2", false) => include_bytes!("../assets/sounds/sheath2.wav"),
        _ => return,
    };
    // память статическая: Windows может играть её и после возврата
    unsafe {
        let _ = PlaySoundW(PCWSTR(wav.as_ptr() as _), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

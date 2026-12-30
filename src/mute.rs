//! Заглушить звук компьютера на время диктовки и вернуть как было.
use crate::store;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

static TURN: AtomicU32 = AtomicU32::new(0);
static LOCK: Mutex<()> = Mutex::new(());

/// Метка на диске: если программу убили посреди диктовки, звук вернём при следующем запуске.
fn mark() -> std::path::PathBuf {
    store::data_dir().join("muted")
}

fn volume(id: Option<&str>) -> windows::core::Result<(String, IAudioEndpointVolume)> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let d = match id {
            Some(id) => all.GetDevice(&windows::core::HSTRING::from(id))?,
            None => all.GetDefaultAudioEndpoint(eRender, eMultimedia)?,
        };
        let p = d.GetId()?;
        let name = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        Ok((name, d.Activate(CLSCTX_ALL, None)?))
    }
}

/// Заглушить чуть позже, чтобы успел прозвенеть клинок.
pub fn on(delay: Duration) {
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        let _g = LOCK.lock();
        if TURN.load(Ordering::SeqCst) != turn {
            return;
        }
        if let Ok((id, v)) = volume(None) {
            // уже выключенный человеком звук не трогаем, иначе потом включили бы его сами
            if unsafe { v.GetMute() }.is_ok_and(|m| !m.as_bool()) && std::fs::create_dir_all(store::data_dir()).and_then(|_| std::fs::write(mark(), id)).is_ok() {
                let _ = unsafe { v.SetMute(true, std::ptr::null()) };
            }
        }
    });
}

/// Вернуть звук, если глушили мы.
pub fn off() {
    TURN.fetch_add(1, Ordering::SeqCst);
    // отдельный поток: у главного своя настройка COM
    let _ = std::thread::spawn(|| {
        let _g = LOCK.lock();
        if let Ok(id) = std::fs::read_to_string(mark()) {
            if let Ok((_, v)) = volume(Some(&id)) {
                let _ = unsafe { v.SetMute(false, std::ptr::null()) };
            }
            let _ = std::fs::remove_file(mark());
        }
    })
    .join();
}

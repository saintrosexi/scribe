//! Окошко, которое рисует сам Windows. Нужно, пока нет WebView2: без него страницы не показать.
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const SIZE: (i32, i32) = (560, 230);
const DONE: u32 = WM_APP + 1;

/// Что показать. `failed`: работа не удалась, ждём щелчка.
struct Look {
    text: String,
    failed: bool,
}
static LOOK: Mutex<Look> = Mutex::new(Look { text: String::new(), failed: false });
static TICK: AtomicU32 = AtomicU32::new(0);
/// Чем кончилось: 0 закрыли, 1 получилось, 2 просят ещё раз.
static END: AtomicIsize = AtomicIsize::new(0);

/// Компонент Windows, который рисует наши окна. Есть в Windows 11 и почти во всех Windows 10; если нет, ставим сами.
pub fn webview() -> bool {
    wry::webview_version().is_ok() || work("Готовлю компьютер. Это один раз, минуту-другую.", install_webview)
}

fn install_webview() -> Result<(), String> {
    let setup = std::env::temp_dir().join(format!("scribe-webview2-{}.exe", std::process::id()));
    std::fs::write(&setup, include_bytes!("../vendor/webview2/MicrosoftEdgeWebview2Setup.exe")).map_err(|e| e.to_string())?;
    let r = std::process::Command::new(&setup).args(["/silent", "/install"]).status();
    let _ = std::fs::remove_file(&setup);
    r.map_err(|e| e.to_string())?;
    // код выхода не показатель: главное, появился ли компонент
    wry::webview_version().map(|_| ()).map_err(|_| "Не удалось поставить WebView2 от Microsoft. Проверь интернет.".into())
}

/// Показать сообщение об ошибке. Щелчок или Esc закрывает.
pub fn fail(text: &str) {
    let text = text.to_string();
    work("", move || Err(text.clone()));
}

/// Делает `job` и показывает окошко. Не вышло: щелчок пробует ещё раз, Esc закрывает.
fn work(text: &str, job: impl Fn() -> Result<(), String> + Send + Sync + 'static) -> bool {
    let job = std::sync::Arc::new(job);
    let once = text.is_empty();
    let hwnd = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let me = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: me.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("ScribeNative"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let k = GetDpiForSystem() as i32;
        let (cx, cy) = (SIZE.0 * k / 96, SIZE.1 * k / 96);
        let (x, y) = ((GetSystemMetrics(SM_CXSCREEN) - cx) / 2, (GetSystemMetrics(SM_CYSCREEN) - cy) / 2);
        let Ok(h) = CreateWindowExW(WS_EX_APPWINDOW, class.lpszClassName, w!("SCRIBE"), WS_POPUP, x, y, cx, cy, None, None, Some(me.into()), None) else {
            return false;
        };
        let round = 72 * k / 96;
        SetWindowRgn(h, Some(CreateRoundRectRgn(0, 0, cx + 1, cy + 1, round, round)), false);
        h
    };
    let start = |first: bool| {
        *LOOK.lock().unwrap() = Look { text: text.to_string(), failed: false };
        let (job, to) = (job.clone(), hwnd.0 as isize);
        std::thread::spawn(move || {
            let r = job();
            let ok = r.is_ok();
            if let Err(e) = r {
                let hint = if once { "Щёлкни, чтобы закрыть." } else { "Щёлкни, чтобы попробовать ещё раз. Esc закрывает." };
                *LOOK.lock().unwrap() = Look { text: format!("{e}\n{hint}"), failed: true };
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(to as _)), DONE, WPARAM(ok as usize), LPARAM(0));
            }
        });
        if first {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                SetTimer(Some(hwnd), 1, 40, None);
            }
        }
    };
    start(true);
    unsafe {
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
            match END.swap(-1, Relaxed) {
                -1 => {}
                2 if !once => start(false),
                r => {
                    let _ = DestroyWindow(hwnd);
                    return r == 1;
                }
            }
        }
    }
    false
}

extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => END.store(-1, Relaxed),
            WM_TIMER => {
                TICK.fetch_add(1, Relaxed);
                let _ = InvalidateRect(Some(h), None, false);
            }
            DONE if wp.0 == 1 => END.store(1, Relaxed),
            WM_LBUTTONUP if LOOK.lock().unwrap().failed => END.store(2, Relaxed),
            WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize && LOOK.lock().unwrap().failed => END.store(0, Relaxed),
            WM_CLOSE => {}
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => paint(h),
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
    }
    LRESULT(0)
}

unsafe fn paint(h: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let to = BeginPaint(h, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        let (cx, cy) = (r.right, r.bottom);
        let px = |v: i32| v * cx / SIZE.0;
        // рисуем в памяти, чтобы не мигало
        let dc = CreateCompatibleDC(Some(to));
        let bmp = CreateCompatibleBitmap(to, cx, cy);
        let old = SelectObject(dc, bmp.into());
        let grey = |v: u32| COLORREF(v | v << 8 | v << 16);
        let back = CreateSolidBrush(grey(14));
        let edge = CreatePen(PS_SOLID, px(1).max(1), grey(87));
        SelectObject(dc, back.into());
        SelectObject(dc, edge.into());
        FillRect(dc, &r, back);
        let _ = RoundRect(dc, 0, 0, cx, cy, px(72), px(72));
        SetBkMode(dc, TRANSPARENT);
        let say = |s: &str, face: PCWSTR, size: i32, ink: u32, top: i32, bottom: i32| {
            let f = CreateFontW(-px(size), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, face);
            let was = SelectObject(dc, f.into());
            SetTextColor(dc, grey(ink));
            let mut at = RECT { left: px(40), top: px(top), right: cx - px(40), bottom: px(bottom) };
            let mut t: Vec<u16> = s.encode_utf16().collect();
            DrawTextW(dc, &mut t, &mut at, DT_CENTER | DT_WORDBREAK | DT_NOPREFIX);
            SelectObject(dc, was);
            let _ = DeleteObject(f.into());
        };
        let look = LOOK.lock().unwrap();
        say("SCRIBE", w!("Sitka Display"), 38, 239, 38, 95);
        say(&look.text, w!("Segoe UI"), 16, 200, 104, 170);
        if !look.failed {
            // по тёмной черте скользит светлый клинок
            let (left, width, y) = (px(140), px(280), px(184));
            let bar = |x: i32, w: i32, v: u32| {
                let b = CreateSolidBrush(grey(v));
                FillRect(dc, &RECT { left: x, top: y, right: x + w, bottom: y + px(3) }, b);
                let _ = DeleteObject(b.into());
            };
            bar(left, width, 47);
            let k = (TICK.load(Relaxed) as f32 / 18.0).sin() * 0.5 + 0.5;
            bar(left + ((width - px(90)) as f32 * k) as i32, px(90), 239);
        }
        let _ = BitBlt(to, 0, 0, cx, cy, Some(dc), 0, 0, SRCCOPY);
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        for o in [bmp.into(), back.into(), edge.into()] {
            let _ = DeleteObject(o);
        }
        let _ = EndPaint(h, &ps);
    }
}

#[cfg(test)]
mod tests {
    /// Показывает окно на экране, поэтому запускается только вручную: cargo test native -- --ignored
    #[test]
    #[ignore]
    fn window_waits_and_closes() {
        assert!(super::work("Готовлю компьютер. Это один раз, минуту-другую.", || {
            std::thread::sleep(std::time::Duration::from_secs(4));
            Ok(())
        }));
    }
}

#![cfg_attr(not(test), windows_subsystem = "windows")]
mod audio;
mod core;
mod hotkey;
mod http;
mod insert;
mod lang;
mod mute;
mod native;
mod polish;
mod setup;
mod sound;
mod store;
mod text;
mod wizard;

use crate::core::{DICTATING, Msg, Out};
use hotkey::Hot;
use insert::Target;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, ResizeDirection, Window, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;
use wry::{WebContext, WebView, WebViewBuilder};

/// Размер плашки записи.
const PILL: (f64, f64) = (440.0, 96.0);

enum User {
    Ipc(Value),
    Core(Out),
    Hot(Hot),
    Show,
    /// Спрятать главное окно к часам.
    Close,
    Quit,
    Menu(String),
    /// Текст не попал в поле ввода: показать окошко.
    Popup(String),
    /// Событие для главного окна из другого потока.
    Tell(&'static str, Value),
    /// Набор языка скачан: (код языка, чем кончилось).
    Lang(String, Result<(), String>),
    /// Сообщение в плашке и в окне.
    Notice(String),
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = args.first().map(String::as_str).unwrap_or_default();
    let me = std::env::current_exe().ok();
    let is_setup = me.as_ref().and_then(|p| p.file_stem()?.to_str().map(|s| s.to_lowercase().contains("setup"))).unwrap_or(false);
    match arg {
        "--uninstall" => return wizard::run(true),
        "--transcribe" => {
            let lang = args.get(2).map_or("ru", String::as_str);
            match core::transcribe(args.get(1).map_or("", String::as_str), lang) {
                Ok(t) => println!("{t}"),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        _ if is_setup => return wizard::run(false),
        _ => {}
    }
    if !native::webview() {
        return;
    }
    if let Some(single) = setup::Single::first() {
        run(single, arg == "--background");
    }
}

fn icon(rec: bool) -> &'static [u8] {
    if rec { include_bytes!("../assets/tray_rec.rgba") } else { include_bytes!("../assets/tray.rgba") }
}

fn hwnd(w: &Window) -> HWND {
    HWND(w.hwnd() as *mut _)
}

/// Показать поверх всех, не отбирая фокус у программы, куда человек пишет.
fn show_quietly(w: &Window) {
    unsafe {
        let _ = SetWindowPos(hwnd(w), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}

fn hide(w: &Window) {
    unsafe {
        let _ = ShowWindow(hwnd(w), SW_HIDE);
    }
}

fn show_main(w: &Window) {
    w.set_visible(true);
    w.set_minimized(false);
    w.set_focus();
}

/// Поставить окно внизу экрана, где сейчас мышь: по центру или справа.
fn place(w: &Window, target: &EventLoopWindowTarget<User>, right: bool) {
    let at = target.cursor_position().unwrap_or(PhysicalPosition::new(0.0, 0.0));
    let Some(m) = target.monitor_from_point(at.x, at.y).or_else(|| target.primary_monitor()) else { return };
    let (p, s, k) = (m.position(), m.size(), m.scale_factor());
    let own = w.outer_size();
    let x = if right { s.width as i32 - own.width as i32 - (24.0 * k) as i32 } else { (s.width as i32 - own.width as i32) / 2 };
    let y = s.height as i32 - own.height as i32 - (64.0 * k) as i32;
    w.set_outer_position(PhysicalPosition::new(p.x + x, p.y + y));
}

/// С какой стороны тянут окно за край.
fn side(s: &str) -> Option<ResizeDirection> {
    Some(match s {
        "n" => ResizeDirection::North,
        "s" => ResizeDirection::South,
        "e" => ResizeDirection::East,
        "w" => ResizeDirection::West,
        "ne" => ResizeDirection::NorthEast,
        "nw" => ResizeDirection::NorthWest,
        "se" => ResizeDirection::SouthEast,
        "sw" => ResizeDirection::SouthWest,
        _ => return None,
    })
}

/// Собрать страницу: общий стиль, катана и фон вставляются в неё целиком.
fn html(page: &str) -> String {
    page.replace("/*COMMON*/", include_str!("../ui/common.css")).replace("/*KATANA*/", include_str!("../ui/katana.js")).replace("/*SCENE*/", include_str!("../ui/scene.js"))
}

fn tell(v: &WebView, kind: &str, data: Value) {
    let _ = v.evaluate_script(&format!("recv({},{})", json!(kind), data));
}

fn run(single: setup::Single, background: bool) {
    let event_loop = EventLoopBuilder::<User>::with_user_event().build();
    // иначе tao читает клавиатуру напрямую, и в нашем окне не срабатывает перехват Caps Lock (hotkey.rs)
    event_loop.set_device_event_filter(tao::event_loop::DeviceEventFilter::Always);
    let proxy = event_loop.create_proxy();
    let send = {
        let proxy = proxy.clone();
        move |u: User| {
            let _ = proxy.send_event(u);
        }
    };

    mute::off(); // если прошлый запуск оборвали посреди диктовки
    let mut settings = store::load();
    hotkey::set(&settings.hotkey, &settings.call_key);

    let win_icon = Icon::from_rgba(icon(false).to_vec(), 32, 32).ok();
    let main_win = WindowBuilder::new()
        .with_title("SCRIBE")
        .with_inner_size(LogicalSize::new(980.0, 680.0))
        .with_min_inner_size(LogicalSize::new(760.0, 600.0))
        // рамки и заголовка нет: края, кнопки и перетаскивание рисует сама страница
        .with_decorations(false)
        .with_undecorated_shadow(false)
        .with_transparent(true)
        .with_window_icon(win_icon.clone())
        .with_visible(false)
        .build(&event_loop)
        .expect("главное окно");
    let pill = WindowBuilder::new()
        .with_title("SCRIBE: запись")
        .with_inner_size(LogicalSize::new(PILL.0, PILL.1))
        .with_decorations(false)
        .with_undecorated_shadow(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_skip_taskbar(true)
        .with_always_on_top(true)
        .with_focusable(false)
        .with_focused(false)
        .with_visible(false)
        .build(&event_loop)
        .expect("плашка записи");
    let _ = pill.set_ignore_cursor_events(true);
    let popup = WindowBuilder::new()
        .with_title("SCRIBE: текст")
        .with_inner_size(LogicalSize::new(440.0, 250.0))
        .with_decorations(false)
        .with_undecorated_shadow(false)
        .with_transparent(true)
        .with_window_icon(win_icon)
        .with_always_on_top(true)
        .with_minimizable(false)
        .with_maximizable(false)
        .with_focused(false)
        .with_visible(false)
        .build(&event_loop)
        .expect("окошко с текстом");

    let mut ctx = WebContext::new(Some(store::data_dir().join("webview")));
    let mut page = |w: &Window, html: &str| -> WebView {
        let send = send.clone();
        let r = WebViewBuilder::new_with_web_context(&mut ctx)
            .with_transparent(true)
            .with_focused(false)
            .with_html(crate::html(html))
            .with_navigation_handler(|url| url.starts_with("about:") || url.starts_with("data:"))
            .with_ipc_handler(move |r| {
                if let Ok(v) = serde_json::from_str(r.body()) {
                    send(User::Ipc(v));
                }
            })
            .build(w);
        r.unwrap_or_else(|e| {
            native::fail(&format!("Окно не открылось: {e}"));
            std::process::exit(1)
        })
    };
    let main_view = page(&main_win, include_str!("../ui/main.html"));
    let pill_view = page(&pill, include_str!("../ui/pill.html"));
    let popup_view = page(&popup, include_str!("../ui/popup.html"));

    let menu = Menu::new();
    let call_item = MenuItem::with_id("call", "Записать созвон", true, None);
    let _ = menu.append_items(&[
        &MenuItem::with_id("show", "Открыть", true, None),
        &call_item,
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("quit", "Выйти", true, None),
    ]);
    let tray: Option<TrayIcon> = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("SCRIBE")
        .with_icon(tray_icon::Icon::from_rgba(icon(false).to_vec(), 32, 32).expect("значок"))
        .build()
        .ok();
    {
        let s = send.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| s(User::Menu(e.id.0.clone())))));
        let s = send.clone();
        TrayIconEvent::set_event_handler(Some(move |e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                s(User::Show);
            }
        }));
        let s = send.clone();
        hotkey::spawn(move |h| s(User::Hot(h)));
        let s = send.clone();
        std::thread::spawn(move || {
            loop {
                match single.wait() {
                    setup::Ask::Show => s(User::Show),
                    setup::Ask::Quit => s(User::Quit),
                }
            }
        });
    }

    let (tx, rx) = channel::<Msg>();
    {
        let s = send.clone();
        core::spawn(settings.clone(), tx.clone(), rx, move |o| s(User::Core(o)));
    }

    let mut phase = "loading";
    let mut call_rows = json!([]);
    let mut call_text = String::new();
    let mut hide_pill: Option<Instant> = None;
    let mut twice = false; // диктовку начали двойным нажатием: у неё свой звук
    let mut by_button = false; // диктовку начали кнопкой в окне: текст остаётся в окне
    if !background {
        show_main(&main_win);
    }

    event_loop.run(move |event, target, flow| {
        let state = |phase: &str, s: &store::Settings| {
            json!({
                "phase": phase, "settings": s, "autostart": setup::autostart(), "hasKey": polish::has_key(),
                "hotkey": hotkey::label(&s.hotkey), "callKey": hotkey::label(&s.call_key),
                "folder": store::records_dir().display().to_string(),
            })
        };
        let go = |m: Msg| {
            let _ = tx.send(m);
        };
        let dictate = |on: bool| {
            if on {
                DICTATING.store(true, Ordering::SeqCst);
                // первый вопрос «где курсор» будит спецвозможности браузеров: к концу фразы они ответят точно
                std::thread::spawn(insert::target);
            }
            go(if on { Msg::StartDictation } else { Msg::StopDictation });
        };
        // новые настройки: применить, сохранить, показать
        let apply = |settings: &store::Settings| {
            hotkey::set(&settings.hotkey, &settings.call_key);
            go(Msg::Settings(settings.clone()));
            if let Err(e) = store::save(settings) {
                send(User::Notice(format!("Настройки не сохранились: {e}")));
            }
        };
        let open_main = || {
            show_main(&main_win);
            tell(&main_view, "seen", json!(true));
        };
        match event {
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if hide_pill.is_some_and(|t| Instant::now() >= t) {
                    hide_pill = None;
                    hide(&pill);
                }
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } => {
                if window_id == popup.id() {
                    hide(&popup);
                } else if window_id == main_win.id() {
                    send(User::Close);
                }
            }
            Event::UserEvent(User::Close) => {
                main_win.set_visible(false);
                tell(&main_view, "seen", json!(false));
                if !settings.tray_told {
                    settings.tray_told = true;
                    apply(&settings);
                    send(User::Notice("SCRIBE остался у часов, справа внизу. Клавиша работает".into()));
                }
            }
            Event::UserEvent(User::Show) => open_main(),
            Event::UserEvent(User::Quit) => go(Msg::Quit),
            Event::UserEvent(User::Menu(id)) => match id.as_str() {
                "show" => open_main(),
                "call" => go(if phase == "call" { Msg::StopCall } else { Msg::StartCall }),
                _ if phase == "loading" => *flow = ControlFlow::Exit,
                _ => go(Msg::Quit),
            },
            Event::UserEvent(User::Hot(h)) => match h {
                Hot::Start | Hot::StartTwice => {
                    twice = h == Hot::StartTwice;
                    by_button = false;
                    dictate(true)
                }
                Hot::Stop => dictate(false),
                Hot::Cancel => go(Msg::Cancel),
                Hot::Tap => {} // остаётся обычным щелчком, см. hotkey.rs
                Hot::Call => go(if phase == "call" { Msg::StopCall } else { Msg::StartCall }),
                Hot::Captured(which, got) => {
                    let mut error = None;
                    match got {
                        Some(Ok(spec)) if spec == if which == "dict" { &settings.call_key } else { &settings.hotkey }.as_str() => {
                            error = Some("Эти клавиши уже заняты в SCRIBE".to_string());
                        }
                        Some(Ok(spec)) => {
                            *if which == "dict" { &mut settings.hotkey } else { &mut settings.call_key } = spec;
                            apply(&settings);
                        }
                        Some(Err(e)) => error = Some(e),
                        None => {}
                    }
                    tell(&main_view, "state", state(phase, &settings));
                    tell(&main_view, "captured", json!({ "which": which, "error": error }));
                }
            },
            Event::UserEvent(User::Tell(kind, v)) => tell(&main_view, kind, v),
            Event::UserEvent(User::Lang(code, done)) => {
                if done.is_ok() {
                    settings.lang = code.clone();
                    apply(&settings);
                }
                tell(&main_view, "langs", lang::list());
                tell(&main_view, "state", state(phase, &settings));
                tell(&main_view, "lang", json!({ "code": code, "done": done.is_ok(), "error": done.err() }));
            }
            Event::UserEvent(User::Notice(s)) => {
                tell(&main_view, "notice", json!(s));
                tell(&pill_view, "notice", json!(s));
                place(&pill, target, false);
                show_quietly(&pill);
                hide_pill = Some(Instant::now() + Duration::from_secs(4));
            }
            Event::UserEvent(User::Popup(text)) => {
                tell(&popup_view, "text", json!(text));
                place(&popup, target, true);
                show_quietly(&popup);
            }
            Event::UserEvent(User::Core(out)) => match out {
                Out::Phase(p) => {
                    let was = phase;
                    phase = p;
                    let rec = matches!(p, "dictation" | "call");
                    if p == "dictation" {
                        sound::play(&settings.sound, if twice { sound::Move::Twice } else { sound::Move::Draw });
                        // звук компьютера не глушим, если его и слушаем
                        if settings.mute && settings.source == "mic" {
                            mute::on(Duration::from_millis(if settings.sound == "off" { 0 } else if twice { 800 } else { 550 }));
                        }
                        twice = false;
                        hide_pill = None;
                        tell(&pill_view, "start", json!(hotkey::label(&settings.hotkey)));
                        place(&pill, target, false);
                        show_quietly(&pill);
                    } else if was == "dictation" {
                        mute::off();
                        // клинок уходит в ножны, потом плашка гаснет
                        sound::play(&settings.sound, sound::Move::Sheath);
                        tell(&pill_view, "stop", json!(null));
                        hide_pill = Some(Instant::now() + Duration::from_millis(900));
                    }
                    if p == "call" {
                        // в окне это видно и так: там открывается созвон
                        tell(&pill_view, "notice", json!("Записываю созвон: микрофон и звук компьютера"));
                        place(&pill, target, false);
                        show_quietly(&pill);
                        hide_pill = Some(Instant::now() + Duration::from_secs(4));
                    }
                    call_item.set_text(if p == "call" { "Закончить созвон" } else { "Записать созвон" });
                    if let Some(t) = &tray {
                        let _ = t.set_icon(tray_icon::Icon::from_rgba(icon(rec).to_vec(), 32, 32).ok());
                        let _ = t.set_tooltip(Some(if rec { "SCRIBE: идёт запись" } else { "SCRIBE" }));
                    }
                    tell(&main_view, "state", state(phase, &settings));
                }
                Out::Live(v) => {
                    if phase == "dictation" {
                        tell(&pill_view, "live", v.clone());
                    }
                    if main_win.is_visible() {
                        tell(&main_view, "live", v);
                    }
                }
                Out::Call(rows, text) => {
                    tell(&main_view, "call", rows.clone());
                    (call_rows, call_text) = (rows, text);
                }
                Out::Level(r) => tell(&main_view, "level", match r {
                    Ok(v) => json!({ "v": v }),
                    Err(e) => json!({ "v": 0, "error": e }),
                }),
                Out::Notice(s) => send(User::Notice(s)),
                Out::Dictated(text, silent) if text.is_empty() => {
                    let why = if silent { "Микрофон молчит. Проверь его в настройках SCRIBE" } else { "Ничего не расслышал" };
                    tell(&pill_view, "empty", json!(why));
                    tell(&main_view, "said", json!({ "text": "", "why": why }));
                    hide_pill = Some(Instant::now() + Duration::from_millis(if silent { 4000 } else { 1500 }));
                }
                Out::Dictated(text, _) => {
                    let send = send.clone();
                    let own = by_button || (main_win.is_visible() && main_win.is_focused());
                    by_button = false;
                    let fix = settings.polish && polish::has_key();
                    std::thread::spawn(move || {
                        // не вышло причесать: печатаем как было, слова важнее красоты
                        let text = if fix {
                            polish::polish(&text).unwrap_or_else(|e| {
                                send(User::Notice(format!("{e}. Вставил без причёсывания")));
                                text
                            })
                        } else {
                            text
                        };
                        let text = text::no_dot(&text).to_string();
                        send(User::Tell("said", json!({ "text": text, "own": own })));
                        if own {
                            return;
                        }
                        let t = insert::target();
                        let typed = t != Target::None && insert::type_text(&format!("{text} "));
                        if t != Target::Field || !typed {
                            send(User::Popup(text));
                        }
                    });
                }
                Out::Quit => {
                    mute::off();
                    *flow = ControlFlow::Exit
                }
            },
            Event::UserEvent(User::Ipc(v)) => {
                let s = v["v"].as_str().unwrap_or_default();
                let notice = |r: Result<(), String>, ok: &str| {
                    tell(&main_view, "notice", json!(r.err().unwrap_or_else(|| ok.to_string())));
                };
                match v["c"].as_str().unwrap_or_default() {
                    "ready" => {
                        let (list, main) = audio::mics();
                        let mics: Vec<Value> = list.iter().map(|(id, name)| json!({ "id": id, "name": name, "main": Some(id) == main.as_ref() })).collect();
                        tell(&main_view, "mics", json!(mics));
                        tell(&main_view, "langs", lang::list());
                        tell(&main_view, "state", state(phase, &settings));
                        tell(&main_view, "call", call_rows.clone());
                    }
                    "dictate" => {
                        by_button = phase != "dictation";
                        dictate(by_button)
                    }
                    "cancel" => go(Msg::Cancel),
                    "probe" => go(Msg::Probe(v["v"] == true)),
                    "capture" => hotkey::capture(s),
                    "no_call_key" => {
                        settings.call_key.clear();
                        apply(&settings);
                        tell(&main_view, "state", state(phase, &settings));
                    }
                    "lang" => {
                        let (send, code) = (send.clone(), s.to_string());
                        std::thread::spawn(move || {
                            let done = match lang::pack_of(&code) {
                                None => Err("Нет такого языка".to_string()),
                                Some(p) if lang::have(p) => Ok(()),
                                Some(p) => lang::download(p, |pct| send(User::Tell("lang", json!({ "code": code, "pct": pct })))),
                            };
                            send(User::Lang(code, done));
                        });
                    }
                    "lang_remove" => {
                        // набор, на котором говорят сейчас, не трогаем
                        if let Some(p) = lang::pack_of(s).filter(|p| lang::pack_of(&settings.lang) != Some(*p)) {
                            if let Err(e) = lang::remove(p) {
                                send(User::Notice(e));
                            }
                            tell(&main_view, "langs", lang::list());
                        }
                    }
                    "gemini_key" => {
                        let done = polish::set_key(s);
                        if s.trim().is_empty() || done.is_err() {
                            settings.polish = false;
                            apply(&settings);
                            tell(&main_view, "key", json!({ "ok": false, "text": done.err().unwrap_or("Ключ удалён".into()) }));
                        } else {
                            let send = send.clone();
                            std::thread::spawn(move || {
                                let r = polish::polish("ну эээ привет, это, как бы, проверка");
                                send(User::Tell("key", match r {
                                    Ok(t) => json!({ "ok": true, "text": format!("Ключ работает. Пример: «{t}»") }),
                                    Err(e) => json!({ "ok": false, "text": e }),
                                }));
                            });
                        }
                        tell(&main_view, "state", state(phase, &settings));
                    }
                    "get_key" => {
                        let _ = std::process::Command::new("explorer").arg("https://aistudio.google.com/apikey").spawn();
                    }
                    "call" => go(if phase == "call" { Msg::StopCall } else { Msg::StartCall }),
                    "settings" => {
                        if let Ok(new) = serde_json::from_value::<store::Settings>(v["v"].clone()) {
                            if new.sound != settings.sound {
                                sound::play(&new.sound, sound::Move::Draw); // дать послушать
                            }
                            settings = new;
                            apply(&settings);
                            tell(&main_view, "state", state(phase, &settings));
                        }
                    }
                    "autostart" => {
                        if let Err(e) = setup::set_autostart(v["v"].as_bool().unwrap_or(false)) {
                            notice(Err(e), "");
                        }
                        tell(&main_view, "state", state(phase, &settings));
                    }
                    "records" => tell(&main_view, "records", store::list()),
                    "read" => tell(&main_view, "record", json!({ "id": s, "text": store::read(s).unwrap_or_default() })),
                    "delete" => {
                        if let Err(e) = store::delete(s) {
                            notice(Err(format!("Не удалилось: {e}")), "");
                        }
                        tell(&main_view, "records", store::list());
                    }
                    "folder" => {
                        let dir = store::records_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::process::Command::new("explorer").arg(dir).spawn();
                    }
                    "copy" => notice(insert::copy(s).map_err(|e| e.message()), "Скопировано"),
                    "copy_call" => notice(insert::copy(&call_text).map_err(|e| e.message()), "Скопировано"),
                    "save_call" => {
                        let r = store::Record::create("call").and_then(|r| r.text(&call_text));
                        notice(r.map_err(|e| format!("Не сохранилось: {e}")), "Сохранено в «Записи»");
                    }
                    "popup_copy" => {
                        if insert::copy(s).is_ok() {
                            hide(&popup);
                        }
                    }
                    "close" => send(User::Close),
                    "min" => main_win.set_minimized(true),
                    "drag" => {
                        let _ = main_win.drag_window();
                    }
                    "resize" => {
                        if let Some(d) = side(s) {
                            let _ = main_win.drag_resize_window(d);
                        }
                    }
                    "popup_drag" => {
                        let _ = popup.drag_window();
                    }
                    "popup_close" => hide(&popup),
                    _ => {}
                }
            }
            _ => {}
        }
        if *flow != ControlFlow::Exit {
            *flow = hide_pill.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        }
    });
}

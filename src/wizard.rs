//! Окно установки и удаления: рисуем сами, без серых окон Windows.
use crate::{lang, native, setup, store, tell};
use serde_json::{Value, json};
use std::path::PathBuf;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::WindowBuilderExtWindows;
use tao::window::{Icon, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

enum Do {
    Page(Value),
    Tell(&'static str, Value),
    Done(Result<Option<PathBuf>, String>),
}

pub fn run(remove: bool) {
    if !native::webview() {
        return;
    }
    let event_loop = EventLoopBuilder::<Do>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let win = WindowBuilder::new()
        .with_title(if remove { "SCRIBE: удаление" } else { "SCRIBE: установка" })
        .with_inner_size(LogicalSize::new(720.0, if remove { 600.0 } else { 640.0 }))
        .with_resizable(false)
        .with_decorations(false)
        .with_undecorated_shadow(false)
        .with_transparent(true)
        .with_window_icon(Icon::from_rgba(crate::icon(false).to_vec(), 32, 32).ok())
        .with_visible(false)
        .build(&event_loop)
        .expect("окно установки");
    if let Some(m) = win.current_monitor().or_else(|| win.primary_monitor()) {
        let (p, s, own) = (m.position(), m.size(), win.outer_size());
        win.set_outer_position(PhysicalPosition::new(p.x + (s.width as i32 - own.width as i32) / 2, p.y + (s.height as i32 - own.height as i32) / 2));
    }
    // служебная папка окна временная: в папке программы её быть не должно
    let tmp = std::env::temp_dir().join(format!("scribe-setup-{}", std::process::id()));
    let mut ctx = WebContext::new(Some(tmp.clone()));
    let page = proxy.clone();
    let view = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_transparent(true)
        .with_html(crate::html(include_str!("../ui/setup.html")))
        .with_navigation_handler(|url| url.starts_with("about:") || url.starts_with("data:"))
        .with_ipc_handler(move |r| {
            if let Ok(v) = serde_json::from_str(r.body()) {
                let _ = page.send_event(Do::Page(v));
            }
        })
        .build(&win);
    let view = match view {
        Ok(v) => v,
        Err(e) => return native::fail(&format!("Окно не открылось: {e}")),
    };
    let mut busy = false;
    let mut exe: Option<PathBuf> = None;
    let mut removed = false;
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let mut quit = false;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => quit = !busy,
            Event::UserEvent(Do::Page(v)) => match v["c"].as_str().unwrap_or_default() {
                "ready" => {
                    // при обновлении оставляем то, что человек уже выбрал
                    let on = !remove && (setup::autostart() || !setup::installed());
                    tell(&view, "mode", json!({ "mode": if remove { "remove" } else { "install" }, "on": on, "lang": store::load().lang, "langs": lang::list() }));
                    win.set_visible(true);
                    win.set_focus();
                }
                "check" => {
                    let p = proxy.clone();
                    std::thread::spawn(move || {
                        let (list, main) = crate::audio::mics();
                        let name = list.iter().find(|m| Some(&m.0) == main.as_ref()).or(list.first()).map(|m| m.1.clone());
                        let _ = p.send_event(Do::Tell("mic", json!({ "allowed": setup::mic_allowed(), "name": name })));
                    });
                }
                "allow" => setup::open_mic_settings(),
                "go" if !busy => {
                    busy = true;
                    let on = v["v"]["on"].as_bool().unwrap_or(false);
                    let code = v["v"]["lang"].as_str().unwrap_or("ru").to_string();
                    let p = proxy.clone();
                    std::thread::spawn(move || {
                        let r = if remove { setup::uninstall(on).map(|_| None) } else { install(on, &code, |pct| drop(p.send_event(Do::Tell("pct", json!(pct))))).map(Some) };
                        let _ = p.send_event(Do::Done(r));
                    });
                }
                "drag" => {
                    let _ = win.drag_window();
                }
                "finish" => {
                    if let Some(e) = &exe {
                        let _ = std::process::Command::new(e).spawn();
                    }
                    quit = true;
                }
                "close" => quit = !busy,
                _ => {}
            },
            Event::UserEvent(Do::Tell(kind, v)) => tell(&view, kind, v),
            Event::UserEvent(Do::Done(r)) => {
                busy = false;
                removed = remove && r.is_ok();
                let error = r.as_ref().err().cloned();
                exe = r.ok().flatten();
                tell(&view, "done", json!(error));
            }
            _ => {}
        }
        if quit {
            setup::sweep(&tmp, removed);
            *flow = ControlFlow::Exit;
        }
    });
}

/// Сначала язык: если он не скачается, на компьютере ничего не поменяется.
fn install(auto: bool, code: &str, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    let pack = lang::pack_of(code).ok_or("Нет такого языка")?;
    if !lang::have(pack) {
        lang::download(pack, progress).map_err(|e| format!("Язык не скачался. {e}. Русский и английский ставятся без интернета."))?;
    }
    let exe = setup::install(auto)?;
    let mut s = store::load();
    if s.lang != code {
        s.lang = code.to_string();
        store::save(&s).map_err(|e| format!("Настройки не сохранились: {e}"))?;
    }
    Ok(exe)
}

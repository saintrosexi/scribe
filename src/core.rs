//! Поток распознавания: владеет моделью, захватом звука и текущей записью.
use crate::audio::{Capture, RATE, Resampler, Source};
use crate::lang;
use crate::store::{Record, Settings, Wav};
use crate::text::{self, Seg};
use serde_json::{Value, json};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use tinyasr::{Event, Files, Models, Options, Session};

/// Идёт ли диктовка. Ставит тот, кто её начинает, снимает этот поток.
pub static DICTATING: AtomicBool = AtomicBool::new(false);

pub enum Msg {
    Settings(Settings),
    StartDictation,
    StopDictation,
    Cancel,
    StartCall,
    StopCall,
    /// Проверка микрофона: только уровень, без распознавания.
    Probe(bool),
    Quit,
    Audio { run: u32, track: usize, pcm: Vec<f32> },
}

/// Что поток сообщает окнам.
pub enum Out {
    /// phase: loading | idle | dictation | call | finishing
    Phase(&'static str),
    /// Уровни, недосказанное, время: много раз в секунду.
    Live(Value),
    /// Готовые реплики созвона: (для окна, для копирования).
    Call(Value, String),
    /// Готовый текст; true: микрофон всё время молчал.
    Dictated(String, bool),
    /// Уровень при проверке микрофона или почему он не включился.
    Level(Result<f32, String>),
    Notice(String),
    Quit,
}

/// Тише этого живой микрофон не бывает: он выключен или это не тот микрофон.
const SILENCE: f32 = 0.0006;
/// Номер «записи» для проверки микрофона.
const PROBE: u32 = u32::MAX;

pub fn load_models(pack: &str) -> Result<Models, String> {
    let unzip = |b: &[u8]| {
        let mut v = Vec::new();
        flate2::read::GzDecoder::new(b).read_to_end(&mut v).map(|_| v).map_err(|e| e.to_string())
    };
    let asr = if pack == lang::BUILT_IN { unzip(include_bytes!("../models/en-ru-uk.tzf.gz"))? } else { unzip(&lang::read(pack)?)? };
    let vad = unzip(include_bytes!("../models/silero_vad.onnx.gz"))?;
    let mut m = Models::load(Files { asr: &asr, vad: &vad })?;
    // физические ядра: больше потоков здесь не ускоряет
    let logical = std::thread::available_parallelism().map_or(2, |n| n.get());
    m.set_threads((logical / 2).clamp(1, 4));
    Ok(m)
}

pub fn session<'m>(m: &'m Models, s: &Settings) -> Result<Session<'m>, String> {
    let t0 = Instant::now();
    let clock: Box<dyn Fn() -> f64> = Box::new(move || t0.elapsed().as_secs_f64());
    let mut session = Session::new(m, &s.lang, Options { clock: Some(clock), ..Default::default() })?;
    let words: Vec<&str> = s.words.split([',', '\n']).map(str::trim).filter(|w| !w.is_empty()).collect();
    session.set_context_phrases(&words, tinyasr::DEFAULT_CONTEXT_SCORE);
    Ok(session)
}

struct Track {
    src: Source,
    cap: Option<Capture>,
    retry: Instant,
    rs: Resampler,
    session: Session<'static>,
    got: u64, // отсчётов 16 кГц уже отдано модели
    partial: String,
    level: f32,
    peak: f32,
    wav: Option<Wav>,
}

impl Track {
    /// Отдать звук модели; готовые фразы добавить в `segs`. Возвращает true, если они появились.
    fn feed(&mut self, pcm: &[f32], segs: &mut Vec<Seg>) -> bool {
        self.got += pcm.len() as u64;
        if let Some(w) = &mut self.wav {
            for x in pcm {
                if w.write_sample((x.clamp(-1.0, 1.0) * 32_767.0) as i16).is_err() {
                    self.wav = None; // диск кончился: текст важнее
                    break;
                }
            }
        }
        let ev = self.session.push(pcm);
        self.take(ev, segs)
    }

    fn take(&mut self, events: Vec<Event>, segs: &mut Vec<Seg>) -> bool {
        let mut fresh = false;
        for e in events {
            match e {
                Event::Commit(w) => {
                    self.partial.clear();
                    if let (Some(a), Some(b)) = (w.first(), w.last()) {
                        segs.push(Seg { src: self.src, start: a.start, end: b.end, text: text::join(&w) });
                        fresh = true;
                    }
                }
                Event::Partial { open, tail } => {
                    self.partial = [text::join(&open), text::join(&tail)].join(" ").trim().to_string();
                }
                Event::Replace(_) | Event::Eou { .. } => {}
            }
        }
        fresh
    }
}

struct Run {
    call: bool,
    t0: Instant,
    stop_at: Option<Instant>,
    tracks: Vec<Track>,
    segs: Vec<Seg>,
    record: Option<Record>,
    shown: Instant,
}

struct Core<F: Fn(Out)> {
    /// Загруженный набор языков. Живёт в куче, пока его не сменит другой, см. `prepare`.
    models: Option<(&'static str, &'static Models)>,
    probe: Option<Capture>,
    level: f32,
    settings: Settings,
    tx: Sender<Msg>,
    out: F,
    run: Option<Run>,
    run_no: u32,
}

pub fn spawn(settings: Settings, tx: Sender<Msg>, rx: Receiver<Msg>, out: impl Fn(Out) + Send + 'static) {
    std::thread::spawn(move || {
        let mut core = Core { models: None, probe: None, level: 0.0, settings, tx, out, run: None, run_no: 0 };
        if let Err(e) = core.prepare() {
            (core.out)(Out::Notice(e));
        }
        core.work(rx);
    });
}

impl<F: Fn(Out)> Core<F> {
    /// Загрузить набор выбранного языка, если сейчас в памяти другой. Во время записи не вызывать.
    fn prepare(&mut self) -> Result<&'static Models, String> {
        let pack = lang::pack_of(&self.settings.lang).ok_or("Выбери язык речи в настройках")?;
        if let Some((p, m)) = self.models
            && p == pack
        {
            return Ok(m);
        }
        assert!(self.run.is_none());
        (self.out)(Out::Phase("loading"));
        let new = load_models(pack).map_err(|e| format!("Язык не загрузился: {e}"));
        let new = new.map(|m| &*Box::leak(Box::new(m)));
        if let Ok(m) = new
            && let Some((_, old)) = self.models.replace((pack, m))
        {
            // SAFETY: создан через Box::leak выше; сессии, которые на него ссылались, жили только внутри `run`, а его нет
            drop(unsafe { Box::from_raw(old as *const Models as *mut Models) });
        }
        (self.out)(Out::Phase("idle"));
        new
    }

    fn work(mut self, rx: Receiver<Msg>) {
        loop {
            let msg = if self.run.is_some() || self.probe.is_some() {
                match rx.recv_timeout(Duration::from_millis(40)) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return,
                }
            };
            match msg {
                Some(Msg::Settings(s)) => {
                    let mic = s.mic != self.settings.mic;
                    self.settings = s;
                    if self.run.is_none()
                        && let Err(e) = self.prepare()
                    {
                        (self.out)(Out::Notice(e));
                    }
                    if mic && self.probe.is_some() {
                        self.probe(true);
                    }
                }
                Some(Msg::Probe(on)) => self.probe(on),
                Some(Msg::StartDictation) => self.start(false),
                Some(Msg::StartCall) => self.start(true),
                Some(Msg::StopDictation) => {
                    // ещё чуть-чуть: последний слог лежит в буфере звуковой карты
                    if let Some(r) = self.run.as_mut().filter(|r| !r.call && r.stop_at.is_none()) {
                        r.stop_at = Some(Instant::now() + Duration::from_millis(200));
                    }
                }
                Some(Msg::StopCall) => {
                    if self.run.as_ref().is_some_and(|r| r.call) {
                        self.finish();
                    }
                }
                Some(Msg::Cancel) => {
                    if self.run.as_ref().is_some_and(|r| !r.call) {
                        let r = self.run.take().unwrap();
                        let Run { tracks, record, .. } = r;
                        drop(tracks); // закрыть wav до удаления папки
                        if let Some(rec) = record {
                            rec.discard();
                        }
                        DICTATING.store(false, Ordering::SeqCst);
                        (self.out)(Out::Phase("idle"));
                    }
                }
                Some(Msg::Quit) => {
                    if self.run.is_some() {
                        self.finish();
                    }
                    return (self.out)(Out::Quit);
                }
                Some(Msg::Audio { run: PROBE, pcm, .. }) if self.probe.is_some() => {
                    self.level = rms(&pcm).max(self.level * 0.85);
                    (self.out)(Out::Level(Ok(self.level)));
                }
                Some(Msg::Audio { run, track, pcm }) if run == self.run_no => self.audio(track, &pcm),
                Some(Msg::Audio { .. }) | None => {}
            }
            self.tick();
        }
    }

    fn probe(&mut self, on: bool) {
        self.probe = None;
        self.level = 0.0;
        if on {
            match self.open(Source::Mic, 0, PROBE) {
                Ok(c) => self.probe = Some(c),
                Err(e) => (self.out)(Out::Level(Err(e))),
            }
        }
    }

    fn open(&self, src: Source, track: usize, run: u32) -> Result<Capture, String> {
        let tx = self.tx.clone();
        Capture::open(src, &self.settings.mic, move |pcm| {
            let _ = tx.send(Msg::Audio { run, track, pcm });
        })
    }

    fn start(&mut self, call: bool) {
        if let Some(r) = &self.run {
            if r.call && !call {
                DICTATING.store(false, Ordering::SeqCst);
                (self.out)(Out::Notice("Идёт созвон, диктовка недоступна".into()));
            }
            return;
        }
        match self.begin(call) {
            Ok(()) => (self.out)(Out::Phase(if call { "call" } else { "dictation" })),
            Err(e) => {
                self.run = None;
                if !call {
                    DICTATING.store(false, Ordering::SeqCst);
                }
                (self.out)(Out::Notice(e));
            }
        }
    }

    fn begin(&mut self, call: bool) -> Result<(), String> {
        let models = self.prepare()?;
        self.run_no += 1;
        let sources: &[Source] = match (call, self.settings.source.as_str()) {
            (true, _) | (_, "both") => &[Source::Mic, Source::Pc],
            (_, "pc") => &[Source::Pc],
            _ => &[Source::Mic],
        };
        let t0 = Instant::now();
        let (mut tracks, mut problems) = (Vec::new(), Vec::new());
        for (i, &src) in sources.iter().enumerate() {
            let cap = self.open(src, i, self.run_no).map_err(|e| problems.push(e)).ok();
            tracks.push(Track {
                src,
                rs: Resampler::new(cap.as_ref().map_or(RATE, |c| c.rate)),
                cap,
                retry: t0 + Duration::from_secs(1),
                session: session(models, &self.settings)?,
                got: 0,
                partial: String::new(),
                level: 0.0,
                peak: 0.0,
                wav: None,
            });
        }
        // созвон продолжаем и с одним источником, второй подключится сам
        if !problems.is_empty() && (!call || problems.len() == tracks.len()) {
            return Err(problems.join(". "));
        }
        let mut record = None;
        if self.settings.keep != "none" {
            let made = Record::create(if call { "call" } else { "dict" }).map_err(|e| e.to_string()).and_then(|r| {
                if self.settings.keep == "audio" {
                    for t in &mut tracks {
                        let name = if t.src == Source::Mic { "mic.wav" } else { "pc.wav" };
                        t.wav = Some(r.wav(name).map_err(|e| e.to_string())?);
                    }
                }
                Ok(r)
            });
            match made {
                Ok(r) => record = Some(r),
                Err(e) => problems.push(format!("Запись не сохранится: {e}")),
            }
        }
        if !problems.is_empty() {
            (self.out)(Out::Notice(problems.join(". ")));
        }
        if call {
            (self.out)(Out::Call(json!([]), String::new()));
        }
        self.run = Some(Run { call, t0, stop_at: None, tracks, segs: Vec::new(), record, shown: t0 });
        Ok(())
    }

    fn audio(&mut self, track: usize, pcm: &[f32]) {
        let Some(r) = &mut self.run else { return };
        let t = &mut r.tracks[track];
        let rms = rms(pcm);
        t.level = rms.max(t.level * 0.85);
        t.peak = t.peak.max(rms);
        let x = t.rs.push(pcm);
        // источник молчал и ничего не присылал: вернуть его на общую шкалу времени
        let due = (r.t0.elapsed().as_secs_f64() * RATE as f64) as u64;
        let behind = due.saturating_sub(t.got + x.len() as u64);
        let mut fresh = false;
        if behind > RATE as u64 / 2 && t.src == Source::Pc {
            fresh |= t.feed(&vec![0.0; behind as usize], &mut r.segs);
        }
        fresh |= t.feed(&x, &mut r.segs);
        if fresh {
            self.publish();
        }
    }

    fn tick(&mut self) {
        let Some(r) = &mut self.run else { return };
        let now = Instant::now();
        let due = (r.t0.elapsed().as_secs_f64() * RATE as f64) as u64;
        let mut fresh = false;
        let mut reopen = Vec::new();
        for (i, t) in r.tracks.iter_mut().enumerate() {
            // Windows не присылает звук компьютера, пока ничего не играет, а модели нужна тишина, чтобы закончить фразу
            let quiet = t.src == Source::Pc || t.cap.is_none();
            if quiet && due > t.got + RATE as u64 {
                let n = due - t.got - RATE as u64 / 2;
                t.level = 0.0;
                fresh |= t.feed(&vec![0.0; n as usize], &mut r.segs);
            }
            if t.cap.as_ref().is_some_and(Capture::failed) {
                t.cap = None;
            }
            if t.cap.is_none() && now >= t.retry {
                t.retry = now + Duration::from_secs(1);
                reopen.push((i, t.src));
            }
        }
        if now.duration_since(r.shown) > Duration::from_millis(80) {
            r.shown = now;
            let level = |s: Source| r.tracks.iter().filter(|t| t.src == s).map(|t| t.level).fold(0.0, f32::max);
            let part = |s: Source| r.tracks.iter().find(|t| t.src == s).map_or("", |t| t.partial.as_str());
            let mut live = json!({
                "secs": r.t0.elapsed().as_secs(), "mic": level(Source::Mic), "pc": level(Source::Pc),
                "micText": part(Source::Mic), "pcText": part(Source::Pc),
            });
            if !r.call {
                let done = text::plain(&r.segs);
                let all: Vec<&str> = [&done, part(Source::Mic), part(Source::Pc)].into_iter().filter(|s| !s.is_empty()).collect();
                let all = all.join(" ");
                let skip = all.chars().count().saturating_sub(160);
                live["silent"] = json!(r.t0.elapsed() > Duration::from_millis(1500) && r.tracks.iter().all(|t| t.src == Source::Mic && t.peak < SILENCE));
                live["tail"] = json!(all.chars().skip(skip).collect::<String>());
            }
            (self.out)(Out::Live(live));
        }
        let stop = r.stop_at.is_some_and(|t| now >= t);
        for (i, src) in reopen {
            if let Ok(c) = self.open(src, i, self.run_no) {
                let t = &mut self.run.as_mut().unwrap().tracks[i];
                t.rs = Resampler::new(c.rate);
                t.cap = Some(c);
            }
        }
        if fresh {
            self.publish();
        }
        if stop {
            self.finish();
        }
    }

    /// Показать реплики созвона и сразу положить их на диск, чтобы сбой не съел разговор.
    fn publish(&self) {
        let Some(r) = self.run.as_ref().filter(|r| r.call) else { return };
        let rows: Value = text::tidy(&r.segs)
            .iter()
            .map(|s| json!({ "me": s.src == Source::Mic, "who": text::who(s.src), "at": s.start as u32, "text": s.text }))
            .collect();
        let dialog = text::dialog(&r.segs);
        if let Some(rec) = &r.record {
            let _ = rec.text(&dialog);
        }
        (self.out)(Out::Call(rows, dialog));
    }

    fn finish(&mut self) {
        let Some(r) = &mut self.run else { return };
        (self.out)(Out::Phase("finishing"));
        for t in &mut r.tracks {
            t.cap = None; // микрофон выключаем сразу
            let ev = t.session.finish();
            t.take(ev, &mut r.segs);
            if let Some(w) = t.wav.take() {
                let _ = w.finalize();
            }
        }
        self.publish();
        let r = self.run.take().unwrap();
        if !r.call {
            let text = text::plain(&r.segs);
            if let Some(rec) = r.record {
                if text.is_empty() {
                    rec.discard();
                } else if let Err(e) = rec.text(&text) {
                    (self.out)(Out::Notice(format!("Запись не сохранилась: {e}")));
                }
            }
            DICTATING.store(false, Ordering::SeqCst);
            let silent = r.tracks.iter().all(|t| t.src == Source::Mic && t.peak < SILENCE);
            (self.out)(Out::Dictated(text, silent));
        }
        (self.out)(Out::Phase("idle"));
        // язык могли сменить во время созвона
        if let Err(e) = self.prepare() {
            (self.out)(Out::Notice(e));
        }
    }
}

fn rms(pcm: &[f32]) -> f32 {
    (pcm.iter().map(|x| x * x).sum::<f32>() / pcm.len().max(1) as f32).sqrt()
}

/// Распознать wav-файл: для проверки без микрофона.
pub fn transcribe(path: &str, code: &str) -> Result<String, String> {
    let mut r = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = r.spec();
    if spec.bits_per_sample != 16 {
        return Err("нужен wav 16 бит".into());
    }
    let x: Vec<f32> = r.samples::<i16>().map(|s| s.map(|v| v as f32 / 32_768.0)).collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    let mono: Vec<f32> = x.chunks(spec.channels as usize).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let m = load_models(lang::pack_of(code).ok_or("нет такого языка")?)?;
    let mut s = session(&m, &Settings { lang: code.into(), ..Default::default() })?;
    let pcm = Resampler::new(spec.sample_rate).push(&mono);
    let mut words = Vec::new();
    let mut take = |ev: Vec<Event>| {
        for e in ev {
            if let Event::Commit(w) = e {
                words.extend(w);
            }
        }
    };
    for c in pcm.chunks(160) {
        take(s.push(c));
    }
    take(s.finish());
    Ok(text::join(&words))
}

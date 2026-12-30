//! Захват микрофона и звука компьютера, перевод в 16 кГц моно.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, SampleFormat, SizedSample};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const RATE: u32 = 16_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Mic,
    Pc,
}

pub struct Capture {
    _stream: cpal::Stream,
    failed: Arc<AtomicBool>,
    pub rate: u32,
}

impl Capture {
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    /// `sink` получает моно-звук с частотой `rate`.
    pub fn open(src: Source, mic_id: &str, sink: impl Fn(Vec<f32>) + Send + 'static) -> Result<Capture, String> {
        let host = cpal::default_host();
        let (device, config) = match src {
            Source::Mic => {
                // выбранный микрофон могли отключить: тогда берём основной
                let chosen = mic_id.parse().ok().and_then(|id| host.device_by_id(&id));
                let d = chosen.or_else(|| host.default_input_device()).ok_or("Микрофон не найден")?;
                let c = d.default_input_config().map_err(|e| explain(src, &e))?;
                (d, c)
            }
            Source::Pc => {
                let d = host.default_output_device().ok_or("Устройство вывода звука не найдено")?;
                let c = d.default_output_config().map_err(|e| explain(src, &e))?;
                (d, c)
            }
        };
        let failed = Arc::new(AtomicBool::new(false));
        let stream = match config.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config, sink, failed.clone(), |x| x),
            SampleFormat::I16 => build::<i16>(&device, &config, sink, failed.clone(), |x| x as f32 / 32_768.0),
            SampleFormat::I32 => build::<i32>(&device, &config, sink, failed.clone(), |x| x as f32 / 2_147_483_648.0),
            f => return Err(format!("Неподдерживаемый формат звука: {f}")),
        }
        .map_err(|e| explain(src, &e))?;
        stream.play().map_err(|e| explain(src, &e))?;
        Ok(Capture { _stream: stream, failed, rate: config.sample_rate() })
    }
}

fn build<T: SizedSample + Send + 'static>(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    sink: impl Fn(Vec<f32>) + Send + 'static,
    failed: Arc<AtomicBool>,
    to_f32: fn(T) -> f32,
) -> Result<cpal::Stream, cpal::Error> {
    let ch = config.channels() as usize;
    device.build_input_stream(
        config.clone().into(),
        move |data: &[T], _: &_| {
            sink(data.chunks_exact(ch).map(|f| f.iter().map(|&x| to_f32(x)).sum::<f32>() / ch as f32).collect());
        },
        move |e: cpal::Error| {
            // эти два сообщения поток не останавливают
            if !matches!(e.kind(), ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun) {
                failed.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

fn explain(src: Source, e: &cpal::Error) -> String {
    match (src, e.kind()) {
        (Source::Mic, ErrorKind::PermissionDenied) => {
            "Windows не даёт доступ к микрофону. Включи его: Параметры → Конфиденциальность → Микрофон".into()
        }
        (Source::Mic, _) => format!("Микрофон не включился: {e}"),
        (Source::Pc, _) => format!("Звук компьютера не записывается: {e}"),
    }
}

/// Микрофоны (id, название) и id основного.
pub fn mics() -> (Vec<(String, String)>, Option<String>) {
    let host = cpal::default_host();
    let id = |d: &cpal::Device| d.id().ok().map(|i| i.to_string());
    let list = host.input_devices().into_iter().flatten();
    let list = list.filter_map(|d| Some((id(&d)?, d.description().ok()?.name().to_string()))).collect();
    (list, host.default_input_device().as_ref().and_then(id))
}

/// Потоковый ресемплер в 16 кГц: таблица sinc-фильтров, по одному на каждую дробную фазу.
pub struct Resampler {
    l: u64,
    m: u64,
    half: i64,
    table: Vec<f32>,
    buf: Vec<f32>,
    base: i64, // номер входного отсчёта, лежащего в buf[0]
    n: u64,    // номер следующего выходного отсчёта
}

impl Resampler {
    pub fn new(rate: u32) -> Resampler {
        let g = gcd(rate, RATE);
        let (l, m) = ((RATE / g) as u64, (rate / g) as u64);
        let ratio = (rate as f64 / RATE as f64).max(1.0);
        let half = (16.0 * ratio).ceil() as i64;
        let fc = 0.5 / ratio * 0.94;
        let mut table = Vec::with_capacity((l as i64 * 2 * half) as usize);
        for ph in 0..l {
            let row: Vec<f64> = (0..2 * half)
                .map(|k| {
                    let x = (k - half + 1) as f64 - ph as f64 / l as f64;
                    let a = 2.0 * std::f64::consts::PI * fc * x;
                    let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                    sinc * (std::f64::consts::FRAC_PI_2 * x / half as f64).cos().powi(2)
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|h| (h / sum) as f32));
        }
        Resampler { l, m, half, table, buf: vec![0.0; half as usize], base: -half, n: 0 }
    }

    pub fn push(&mut self, x: &[f32]) -> Vec<f32> {
        self.buf.extend_from_slice(x);
        let end = self.base + self.buf.len() as i64;
        let width = 2 * self.half as usize;
        let mut out = Vec::with_capacity((x.len() as u64 * self.l / self.m) as usize + 1);
        loop {
            let t = self.n * self.m;
            let (i, ph) = ((t / self.l) as i64, (t % self.l) as usize);
            let first = i - self.half + 1;
            if i + self.half >= end {
                let drop = (first - self.base).clamp(0, self.buf.len() as i64);
                self.buf.drain(..drop as usize);
                self.base += drop;
                return out;
            }
            let at = (first - self.base) as usize;
            let h = &self.table[ph * width..(ph + 1) * width];
            out.push(self.buf[at..at + width].iter().zip(h).map(|(a, b)| a * b).sum());
            self.n += 1;
        }
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64) -> Vec<f32> {
        (0..rate).map(|i| (2.0 * std::f64::consts::PI * hz * i as f64 / rate as f64).sin() as f32).collect()
    }
    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn keeps_speech_and_cuts_aliases() {
        for rate in [8_000, 16_000, 44_100, 48_000, 96_000] {
            let mut r = Resampler::new(rate);
            // кусками разной длины: стыки не должны быть слышны
            let mut out = Vec::new();
            for c in tone(rate, 1000.0).chunks(331) {
                out.extend(r.push(c));
            }
            assert!((out.len() as i64 - 16_000).abs() < 40, "{rate}: {}", out.len());
            let want = tone(RATE, 1000.0);
            let err: Vec<f32> = out[200..15_000].iter().zip(&want[200..]).map(|(a, b)| a - b).collect();
            assert!(rms(&err) < 0.01, "{rate}: {}", rms(&err));
        }
        let out = Resampler::new(48_000).push(&tone(48_000, 11_000.0));
        assert!(rms(&out[200..15_000]) < 0.01, "зеркальная частота не подавлена");
    }
}

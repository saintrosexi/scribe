//! Настройки и записи. Всё лежит только на этом компьютере.
use crate::audio::RATE;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    pub lang: String,   // код языка из lang.rs
    pub hotkey: String, // сочетание для диктовки, см. hotkey.rs
    pub call_key: String, // сочетание для созвона, пусто = нет
    pub source: String, // mic | pc | both
    pub mic: String,    // id микрофона, пусто = основной
    pub keep: String,   // none | text | audio
    pub sound: String,  // 1 | 2 | off
    pub words: String,  // свои слова, через запятую или с новой строки
    pub mute: bool,     // глушить звук компьютера, пока человек диктует
    pub polish: bool,   // причёсывать текст через Google
    pub ready: bool,    // знакомство пройдено
    pub tray_told: bool, // уже сказали, что окно прячется к часам
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            lang: "ru".into(),
            hotkey: "ctrl+win".into(),
            call_key: "ctrl+alt+vk52".into(),
            source: "mic".into(),
            mic: String::new(),
            keep: "none".into(),
            sound: "1".into(),
            words: String::new(),
            mute: false,
            polish: false,
            ready: false,
            tray_told: false,
        }
    }
}

/// Не «Документы»: их OneDrive часто сам уносит в облако.
pub fn data_dir() -> PathBuf {
    match std::env::var_os("SCRIBE_DATA") {
        Some(d) => d.into(),
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("нет LOCALAPPDATA")).join("Scribe"),
    }
}

pub fn records_dir() -> PathBuf {
    data_dir().join("records")
}

pub fn load() -> Settings {
    fs::read(data_dir().join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(s: &Settings) -> std::io::Result<()> {
    let dir = data_dir();
    fs::create_dir_all(&dir)?;
    let tmp = dir.join("settings.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
    fs::rename(tmp, dir.join("settings.json"))
}

pub type Wav = hound::WavWriter<std::io::BufWriter<fs::File>>;

/// Папка одной записи: text.txt и, если просили, звук.
pub struct Record {
    dir: PathBuf,
}

impl Record {
    pub fn create(kind: &str) -> std::io::Result<Record> {
        let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
        let root = records_dir();
        fs::create_dir_all(&root)?;
        let mut n = 1;
        loop {
            let tail = if n == 1 { String::new() } else { format!("-{n}") };
            let dir = root.join(format!("{stamp}{tail}_{kind}"));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Record { dir }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
                Err(e) => return Err(e),
            }
        }
    }

    pub fn text(&self, text: &str) -> std::io::Result<()> {
        fs::write(self.dir.join("text.txt"), text)
    }

    pub fn wav(&self, name: &str) -> Result<Wav, hound::Error> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        hound::WavWriter::create(self.dir.join(name), spec)
    }

    pub fn discard(self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Имя папки приходит из окна: пускаем только то, что могли создать сами.
fn record_path(id: &str) -> Option<PathBuf> {
    let ok = (id.ends_with("_call") || id.ends_with("_dict"))
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let p = records_dir().join(id);
    (ok && p.is_dir()).then_some(p)
}

pub fn list() -> Value {
    let mut ids: Vec<String> = fs::read_dir(records_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|id| record_path(id).is_some())
        .collect();
    ids.sort_by(|a, b| b.cmp(a));
    ids.iter()
        .map(|id| {
            let dir = records_dir().join(id);
            let text = fs::read_to_string(dir.join("text.txt")).unwrap_or_default();
            let audio = dir.join("mic.wav").exists() || dir.join("pc.wav").exists();
            json!({ "id": id, "call": id.ends_with("_call"), "audio": audio,
                    "preview": text.chars().take(160).collect::<String>() })
        })
        .collect()
}

pub fn read(id: &str) -> Option<String> {
    fs::read_to_string(record_path(id)?.join("text.txt")).ok()
}

pub fn delete(id: &str) -> std::io::Result<()> {
    match record_path(id) {
        Some(p) => fs::remove_dir_all(p),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_settings_round_trip() {
        let dir = std::env::temp_dir().join(format!("scribe-test-{}", std::process::id()));
        // единственный тест, который читает эту переменную
        unsafe { std::env::set_var("SCRIBE_DATA", &dir) };
        assert_eq!(load(), Settings::default());
        let s = Settings { keep: "audio".into(), ..Default::default() };
        save(&s).unwrap();
        assert_eq!(load(), s);

        let (a, b) = (Record::create("call").unwrap(), Record::create("call").unwrap());
        a.text("[00:00] Я: Привет\n").unwrap();
        assert_ne!(a.dir, b.dir);
        b.discard();
        let l = list();
        assert_eq!(l.as_array().unwrap().len(), 1);
        let id = l[0]["id"].as_str().unwrap();
        assert_eq!(read(id).unwrap(), "[00:00] Я: Привет\n");
        for bad in ["..", "../records_call", "..\\x_call", "", "C:\\Windows_call"] {
            assert!(record_path(bad).is_none(), "{bad}");
        }
        delete(id).unwrap();
        assert!(list().as_array().unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}

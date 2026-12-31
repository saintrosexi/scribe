//! Куски распознанной речи: порядок, отсев эха, готовый текст.
use crate::audio::Source;
use tinyasr::Word;

#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub src: Source,
    pub start: f32,
    pub end: f32,
    pub text: String,
}

pub fn join(words: &[Word]) -> String {
    let mut s = String::new();
    for w in words {
        if !s.is_empty() && !w.join {
            s.push(' ');
        }
        s.push_str(&w.text);
    }
    s
}

fn tokens(s: &str) -> Vec<String> {
    s.split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Без наушников микрофон слышит колонки, и чужая фраза приходит дважды.
/// Кусок с микрофона считается эхом, если почти все его слова в тот же момент звучали на компьютере.
fn is_echo(mic: &Seg, segs: &[Seg]) -> bool {
    let own = tokens(&mic.text);
    if own.is_empty() {
        return false;
    }
    let short = own.len() < 3;
    let gap = if short { 0.0 } else { 1.5 };
    let mut heard: Vec<String> = segs
        .iter()
        .filter(|s| s.src == Source::Pc && s.start < mic.end + gap && s.end > mic.start - gap)
        .flat_map(|s| tokens(&s.text))
        .collect();
    let same = own
        .iter()
        .filter(|w| heard.iter().position(|h| h == *w).map(|i| heard.swap_remove(i)).is_some())
        .count();
    same as f32 / own.len() as f32 >= if short { 1.0 } else { 0.7 }
}

/// По времени, без эха, подряд идущие куски одного источника склеены.
pub fn tidy(segs: &[Seg]) -> Vec<Seg> {
    let mut v: Vec<Seg> = segs.iter().filter(|s| s.src == Source::Pc || !is_echo(s, segs)).cloned().collect();
    v.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut out: Vec<Seg> = Vec::new();
    for s in v {
        match out.last_mut() {
            Some(p) if p.src == s.src && s.start - p.end < 5.0 && p.text.chars().count() < 500 => {
                p.text.push(' ');
                p.text.push_str(&s.text);
                p.end = p.end.max(s.end);
            }
            _ => out.push(s),
        }
    }
    out
}

pub fn plain(segs: &[Seg]) -> String {
    tidy(segs).iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// Диктовка вставляется без точки в самом конце. Точки внутри, «?», «!» и многоточие остаются.
pub fn no_dot(s: &str) -> &str {
    let s = s.trim_end();
    match s.strip_suffix(['.', '。', '।']) {
        Some(cut) if !cut.is_empty() && !cut.ends_with('.') => cut,
        _ => s,
    }
}

pub fn who(src: Source) -> &'static str {
    match src {
        Source::Mic => "Я",
        Source::Pc => "Собеседник",
    }
}

pub fn dialog(segs: &[Seg]) -> String {
    tidy(segs)
        .iter()
        .map(|s| format!("[{:02}:{:02}] {}: {}\n", s.start as u32 / 60, s.start as u32 % 60, who(s.src), s.text))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Source::*;

    fn seg(src: Source, start: f32, end: f32, text: &str) -> Seg {
        Seg { src, start, end, text: text.into() }
    }

    #[test]
    fn echo_is_dropped_and_own_words_stay() {
        let segs = [
            seg(Mic, 1.2, 4.1, "Давайте перенесём встречу завтра."),
            seg(Pc, 1.0, 4.0, "Давайте перенесём встречу на завтра."),
            seg(Mic, 4.5, 6.0, "Хорошо, завтра мне удобно."),
            // те же слова, но позже: это уже ответ
            seg(Mic, 20.0, 23.0, "Давайте перенесём встречу на завтра."),
        ];
        let t = tidy(&segs);
        assert_eq!(t.len(), 3);
        assert_eq!((t[0].src, t[1].src), (Pc, Mic));
        assert_eq!(t[1].text, "Хорошо, завтра мне удобно.");
    }

    #[test]
    fn short_answer_is_not_echo() {
        let segs = [seg(Pc, 0.0, 1.0, "Да?"), seg(Mic, 1.4, 1.8, "Да.")];
        assert_eq!(dialog(&segs), "[00:00] Собеседник: Да?\n[00:01] Я: Да.\n");
    }

    #[test]
    fn last_dot_is_dropped() {
        assert_eq!(no_dot("Привет. Как дела."), "Привет. Как дела");
        assert_eq!(no_dot("Придёшь? "), "Придёшь?");
        assert_eq!(no_dot("Ура!"), "Ура!");
        assert_eq!(no_dot("Ну не знаю..."), "Ну не знаю...");
        assert_eq!(no_dot("你好。"), "你好");
    }

    #[test]
    fn neighbours_are_glued() {
        let segs = [seg(Mic, 3.0, 4.0, "Два."), seg(Mic, 0.0, 1.0, "Раз."), seg(Mic, 60.0, 61.0, "Три.")];
        assert_eq!(tidy(&segs).len(), 2);
        assert_eq!(plain(&segs), "Раз. Два. Три.");
    }
}

//! Языки TinyASR. Русский и английский внутри программы, остальные скачиваются один раз с HuggingFace.
use crate::{http, store};
use serde_json::{Value, json};
use std::path::PathBuf;

/// Набор, который лежит внутри программы.
pub const BUILT_IN: &str = "en-ru-uk";
/// Версия моделей закреплена: файл обязан совпасть с контрольной суммой.
const FROM: &str = "/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models/";

/// (набор, размер в байтах, SHA-256)
const PACKS: &[(&str, u64, &str)] = &[
    ("am", 36730123, "51a75b6df8bdc1b1d220015c5a9849499dfe63b8e1c59b7e9d4fa5777f6bb827"),
    ("ar", 31288180, "ab77dcb6a17fd2b4b0d0ecf1534f6b1147ab28dbabcd6e5a4c4340bdd5eeb4e3"),
    ("be", 36771925, "550c75a2e67f7d9a8f9a294a30d174ea3d4e6823035ce7905581f034c406f744"),
    ("bg-sr-hr-bs-sl-mk", 36792910, "5a0818f88129b4ca15a6e5684901329a056661d9b8b8025d69ac8bb242d9d189"),
    ("bn", 35834382, "acf676cdf33b97072f83224a5af7af105f1a4d86d7e448b6a4afc5d387cba791"),
    ("el", 35845004, "d3f8672c1908d2bcc34c92ee33b32ea89deea0c0e94559b923d5b4a7f3cc2361"),
    ("en-es-it-pt", 32201841, "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20"),
    ("en-km", 30127841, "3c967ecf85208ef859f8610084df306b844f01a82f072aeda1413f960774d590"),
    ("fa", 35815690, "88dce8f9af55e337f325834222808017fe5764a35e5a8ac52375b4779808e71f"),
    ("fr-de", 32274593, "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226"),
    ("gu-bn-pa-si-or-as", 38290793, "5199fb8981ed019731d7baa1b078043607814b9c10ee76f0ef741a4583d9c83d"),
    ("he", 37799563, "dcda824d137c690816796803af6dfccaab82beb3a1d9387e446803b12aa2d365"),
    ("hi-mr-ur", 31845582, "e3e961db0dfb0fc7508b70015280a1e7aae97d5a458840ca08b7d475e59a94ed"),
    ("hu-fi-et", 37774766, "1a9748a89206e1dd0d34111d36e9c26e6ce81118da9258287601adcaaebca353"),
    ("id-ms", 31307736, "5f4dc3a9a59b4ffbac3dfcef3cbd487c1859cb3967f38c1400e7a85230ae7eac"),
    ("ja", 38764152, "a45ae9ceefd835f445129186d305162ee40a2c7603b2c8bd762e4a51cbb303d7"),
    ("ka-hy", 36813389, "28977ea8f4dae34968e1bc8f717dc8c34773fdbad97e5991c4fa369e22e5d73b"),
    ("kk-ky", 37766858, "9af0bc3bb49824d7c5e02a9f81118b19d5d8984af75479a8ab18e8e0ccc7bd12"),
    ("ko", 37771646, "90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0"),
    ("ku", 36787158, "142e1985f19571e75761fecd7d40d27d67f6c21090e4245cdebbb28205b08ae8"),
    ("lt-lv", 36807639, "908d833e27a77289c20ff114b9567e45836d33eb7b79af037df649906b7d6991"),
    ("mn", 36715471, "4ad0c074a4996f2e7de27a96504b5967fb53dc218b1c701c7c7b34d87f50f295"),
    ("my", 35838550, "d0deec7b8c745e5f66424c3b98e745d300b0c5f881372a040216dfcbdffda7ce"),
    ("nl-sv-no-da-is-af", 38278216, "f3953e13b986071c11fc333ae6d9ca973fc0a67e9364fb5203e4ac7082e8d234"),
    ("pl-cs-sk", 31813763, "66ecf9a7b787e9dc77e8b1eb56357e38f309101ea8c531825b34961f8da891fd"),
    ("ro-sq", 36809390, "3ded1e7a2330cf38ebabbf1521d90f91ab6f3c32fbf01be009910fc190546d91"),
    ("ta-te-kn-ml", 38749394, "650a602c38c3472f0edc7aed79419fa059dc1b8887dc2e49e2333503add04853"),
    ("tg", 36742394, "362f72d70df36b7c7dfeb78b440165d2c3035468dcb39eed0997aa371ebe2f69"),
    ("th-lo", 36804870, "0293cfe94a3a344c308365e348570427d6436f7bcc737da961d69eedc4c2b7d8"),
    ("tk", 36778359, "17c8a03f92f6a80f3d20536fea81b685b8fe801f7b2226c767cf0f27fb27c967"),
    ("tr-az", 31313496, "8c24de3262e4615cb0734a32be7ebf9e48eaddf60d9a9bfd4f95d16bb0691a78"),
    ("tt-ba", 37754681, "3417ec872ce7cd9fff0935534a01d788d05b66d5c3e1b6c84f2b46d020442052"),
    ("uz", 34192838, "28593eb4d94907077162a508c3953913e25ee1ae7e1c49888812e86e4a955546"),
    ("vi", 36794068, "57435cb0ccc03aabd571b15fe550dcb5474f7abc75d4e7f541aaa7d5cf6d25fe"),
    ("yue", 39728127, "8e7cce5aed5c546930259bb7f0eb5073b72194c2a403775b5b30e00c32fec29e"),
    ("zh", 37248428, "533cd1ccf30fc6f4e0308dfa81f80f0323bacc51a927c1850a24e7a8e176bb59"),
];

/// (код в TinyASR, по-русски, на самом языке, набор)
const LANGS: &[(&str, &str, &str, &str)] = &[
    ("ru", "Русский", "Русский", "en-ru-uk"),
    ("en", "Английский", "English", "en-ru-uk"),
    ("az", "Азербайджанский", "Azərbaycan", "tr-az"),
    ("sq", "Албанский", "Shqip", "ro-sq"),
    ("am", "Амхарский", "አማርኛ", "am"),
    ("ar", "Арабский", "العربية", "ar"),
    ("hy", "Армянский", "Հայերեն", "ka-hy"),
    ("as", "Ассамский", "অসমীয়া", "gu-bn-pa-si-or-as"),
    ("af", "Африкаанс", "Afrikaans", "nl-sv-no-da-is-af"),
    ("ba", "Башкирский", "Башҡортса", "tt-ba"),
    ("be", "Белорусский", "Беларуская", "be"),
    ("bn", "Бенгальский", "বাংলা", "bn"),
    ("my", "Бирманский", "မြန်မာ", "my"),
    ("bg", "Болгарский", "Български", "bg-sr-hr-bs-sl-mk"),
    ("bs", "Боснийский", "Bosanski", "bg-sr-hr-bs-sl-mk"),
    ("hu", "Венгерский", "Magyar", "hu-fi-et"),
    ("vi", "Вьетнамский", "Tiếng Việt", "vi"),
    ("el", "Греческий", "Ελληνικά", "el"),
    ("ka", "Грузинский", "ქართული", "ka-hy"),
    ("gu", "Гуджарати", "ગુજરાતી", "gu-bn-pa-si-or-as"),
    ("da", "Датский", "Dansk", "nl-sv-no-da-is-af"),
    ("he", "Иврит", "עברית", "he"),
    ("id", "Индонезийский", "Indonesia", "id-ms"),
    ("is", "Исландский", "Íslenska", "nl-sv-no-da-is-af"),
    ("es", "Испанский", "Español", "en-es-it-pt"),
    ("it", "Итальянский", "Italiano", "en-es-it-pt"),
    ("kk", "Казахский", "Қазақша", "kk-ky"),
    ("kn", "Каннада", "ಕನ್ನಡ", "ta-te-kn-ml"),
    ("yue", "Кантонский", "粵語", "yue"),
    ("ky", "Киргизский", "Кыргызча", "kk-ky"),
    ("zh-Hans", "Китайский, упрощённый", "简体中文", "zh"),
    ("zh-Hant", "Китайский, традиционный", "繁體中文", "zh"),
    ("ko", "Корейский", "한국어", "ko"),
    ("ku-Kurmanji", "Курдский, курманджи", "Kurmancî", "ku"),
    ("ku-Sorani", "Курдский, сорани", "سۆرانی", "ku"),
    ("km", "Кхмерский", "ខ្មែរ", "en-km"),
    ("lo", "Лаосский", "ລາວ", "th-lo"),
    ("lv", "Латышский", "Latviešu", "lt-lv"),
    ("lt", "Литовский", "Lietuvių", "lt-lv"),
    ("mk", "Македонский", "Македонски", "bg-sr-hr-bs-sl-mk"),
    ("ms", "Малайский", "Melayu", "id-ms"),
    ("ml", "Малаялам", "മലയാളം", "ta-te-kn-ml"),
    ("mr", "Маратхи", "मराठी", "hi-mr-ur"),
    ("mn", "Монгольский", "Монгол", "mn"),
    ("de", "Немецкий", "Deutsch", "fr-de"),
    ("nl", "Нидерландский", "Nederlands", "nl-sv-no-da-is-af"),
    ("no-Bokmål", "Норвежский, букмол", "Norsk bokmål", "nl-sv-no-da-is-af"),
    ("no-Nynorsk", "Норвежский, нюнорск", "Norsk nynorsk", "nl-sv-no-da-is-af"),
    ("or", "Ория", "ଓଡ଼ିଆ", "gu-bn-pa-si-or-as"),
    ("pa", "Панджаби", "ਪੰਜਾਬੀ", "gu-bn-pa-si-or-as"),
    ("fa", "Персидский", "فارسی", "fa"),
    ("pl", "Польский", "Polski", "pl-cs-sk"),
    ("pt", "Португальский", "Português", "en-es-it-pt"),
    ("ro", "Румынский", "Română", "ro-sq"),
    ("sr", "Сербский, кириллица", "Српски", "bg-sr-hr-bs-sl-mk"),
    ("sr_latn", "Сербский, латиница", "Srpski", "bg-sr-hr-bs-sl-mk"),
    ("si", "Сингальский", "සිංහල", "gu-bn-pa-si-or-as"),
    ("sk", "Словацкий", "Slovenčina", "pl-cs-sk"),
    ("sl", "Словенский", "Slovenščina", "bg-sr-hr-bs-sl-mk"),
    ("tg", "Таджикский", "Тоҷикӣ", "tg"),
    ("th", "Тайский", "ไทย", "th-lo"),
    ("ta", "Тамильский", "தமிழ்", "ta-te-kn-ml"),
    ("tt", "Татарский", "Татарча", "tt-ba"),
    ("te", "Телугу", "తెలుగు", "ta-te-kn-ml"),
    ("tr", "Турецкий", "Türkçe", "tr-az"),
    ("tk", "Туркменский", "Türkmençe", "tk"),
    ("uz-Latn", "Узбекский, латиница", "Oʻzbekcha", "uz"),
    ("uz-Cyrl", "Узбекский, кириллица", "Ўзбекча", "uz"),
    ("ur", "Урду", "اردو", "hi-mr-ur"),
    ("fi", "Финский", "Suomi", "hu-fi-et"),
    ("fr", "Французский", "Français", "fr-de"),
    ("hi", "Хинди", "हिन्दी", "hi-mr-ur"),
    ("hr", "Хорватский", "Hrvatski", "bg-sr-hr-bs-sl-mk"),
    ("cs", "Чешский", "Čeština", "pl-cs-sk"),
    ("sv", "Шведский", "Svenska", "nl-sv-no-da-is-af"),
    ("et", "Эстонский", "Eesti", "hu-fi-et"),
    ("ja", "Японский", "日本語", "ja"),
];

pub fn pack_of(lang: &str) -> Option<&'static str> {
    LANGS.iter().find(|l| l.0 == lang).map(|l| l.3)
}

fn file(pack: &str) -> PathBuf {
    store::data_dir().join("models").join(format!("{pack}.tzf.gz"))
}

pub fn have(pack: &str) -> bool {
    pack == BUILT_IN || file(pack).is_file()
}

/// Сжатая модель скачанного набора.
pub fn read(pack: &str) -> Result<Vec<u8>, String> {
    std::fs::read(file(pack)).map_err(|_| "Этот язык ещё не скачан. Выбери его в настройках ещё раз".into())
}

/// Список для окна.
pub fn list() -> Value {
    let size = |p: &str| PACKS.iter().find(|x| x.0 == p).map_or(0, |x| x.1 / 1_000_000);
    LANGS.iter().map(|&(code, ru, own, pack)| json!({ "code": code, "ru": ru, "own": own, "have": have(pack), "mb": size(pack), "pack": pack, "inside": pack == BUILT_IN })).collect()
}

/// Удалить скачанный набор. Русский с английским лежат внутри программы, их файла на диске нет.
pub fn remove(pack: &str) -> Result<(), String> {
    if !PACKS.iter().any(|p| p.0 == pack) {
        return Err("Нет такого языка".into());
    }
    std::fs::remove_file(file(pack)).map_err(|e| format!("Язык не удалился: {e}"))
}

pub fn download(pack: &str, progress: impl FnMut(u64)) -> Result<(), String> {
    let &(_, size, sum) = PACKS.iter().find(|p| p.0 == pack).ok_or("Нет такого языка")?;
    let data = http::get("huggingface.co", &format!("{FROM}{pack}.tzf.gz"), size, progress)?;
    if http::sha256(&data) != sum {
        return Err("Файл языка скачался с ошибкой. Попробуй ещё раз".into());
    }
    let to = file(pack);
    let tmp = to.with_extension("part");
    let put = || {
        std::fs::create_dir_all(to.parent().unwrap())?;
        std::fs::write(&tmp, &data)?;
        std::fs::rename(&tmp, &to)
    };
    put().map_err(|e: std::io::Error| format!("Язык не сохранился на диск: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_a_pack() {
        for l in LANGS {
            assert!(l.3 == BUILT_IN || PACKS.iter().any(|p| p.0 == l.3), "{}", l.0);
            assert_eq!(LANGS.iter().filter(|x| x.0 == l.0).count(), 1, "{}", l.0);
        }
        assert!(pack_of("uk").is_none());
    }
}

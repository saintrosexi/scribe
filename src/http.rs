//! HTTPS средствами Windows. Нужен в двух случаях: скачать язык и, если человек сам включил, причесать текст.
use std::ffi::c_void;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::core::{HSTRING, PCWSTR, w};

struct Handle(*mut c_void);

impl Handle {
    fn new(h: *mut c_void) -> Result<Handle, String> {
        if h.is_null() { Err(offline(windows::core::Error::from_thread())) } else { Ok(Handle(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn offline(e: windows::core::Error) -> String {
    format!("Нет связи с сервером (код {})", e.code().0 & 0xFFFF)
}

/// Возвращает (код ответа, тело). `timeout` в миллисекундах на каждый шаг.
fn ask(host: &str, path: &str, headers: &str, body: Option<&[u8]>, timeout: i32, mut got: impl FnMut(u64)) -> Result<(u32, Vec<u8>), String> {
    unsafe {
        let s = Handle::new(WinHttpOpen(w!("SCRIBE"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(s.0, timeout, timeout, timeout, timeout).map_err(offline)?;
        let c = Handle::new(WinHttpConnect(s.0, &HSTRING::from(host), 443, 0))?;
        let verb = if body.is_some() { w!("POST") } else { w!("GET") };
        let r = Handle::new(WinHttpOpenRequest(
            c.0, verb, &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE,
        ))?;
        let h: Vec<u16> = headers.encode_utf16().collect();
        let b = body.unwrap_or_default();
        let (h, p) = ((!h.is_empty()).then_some(h.as_slice()), (!b.is_empty()).then_some(b.as_ptr() as *const c_void));
        WinHttpSendRequest(r.0, h, p, b.len() as u32, b.len() as u32, 0).map_err(offline)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(offline)?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(
            r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut code as *mut u32 as _), &mut n, std::ptr::null_mut(),
        )
        .map_err(offline)?;
        let (mut out, mut buf) = (Vec::new(), vec![0u8; 1 << 16]);
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut n).map_err(offline)?;
            if n == 0 {
                return Ok((code, out));
            }
            out.extend_from_slice(&buf[..n as usize]);
            if out.len() > 100_000_000 {
                return Err("Сервер прислал слишком большой файл".into());
            }
            got(out.len() as u64);
        }
    }
}

/// Скачать файл. `progress` получает проценты.
pub fn get(host: &str, path: &str, size: u64, mut progress: impl FnMut(u64)) -> Result<Vec<u8>, String> {
    let mut last = 0;
    let (code, data) = ask(host, path, "", None, 20_000, |n| {
        let p = (n * 100 / size.max(1)).min(100);
        if p != last {
            last = p;
            progress(p);
        }
    })?;
    if code == 200 { Ok(data) } else { Err(format!("Сервер не отдал файл (ответ {code})")) }
}

pub fn post(host: &str, path: &str, headers: &str, body: &[u8], timeout: i32) -> Result<(u32, Vec<u8>), String> {
    ask(host, path, headers, Some(body), timeout, |_| {})
}

pub fn sha256(data: &[u8]) -> String {
    let mut h = [0u8; 32];
    let _ = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut h) };
    h.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn sha256_known_value() {
        assert_eq!(super::sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}

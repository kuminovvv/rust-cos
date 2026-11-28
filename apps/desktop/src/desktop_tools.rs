//! Built-in, local Windows MCP server. No global desktop capture, input,
//! activation, launch, or background polling. Each screenshot targets an
//! explicitly selected, visible, non-minimized top-level window.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};

pub const ARG: &str = "--desktop-mcp";
pub const SERVER: &str = "rust-cos-desktop";
const LIMIT: usize = 1024 * 1024;

pub fn catalog() -> Value {
    json!([
        {"name":"list_windows","description":"List visible titled Windows application windows (including minimized windows). Titles may contain private information; only request when needed.","inputSchema":{"type":"object","properties":{},"additionalProperties":false}},
        {"name":"capture_window","description":"Capture a selected visible, non-minimized window by its exact handle, process ID and title from list_windows. Protected windows and unavailable captures are rejected. No full-screen capture. Manual use only in this release.","inputSchema":{"type":"object","properties":{"handle":{"type":"string"},"pid":{"type":"integer"},"title":{"type":"string"}},"required":["handle","pid","title"],"additionalProperties":false}}
    ])
}

fn text_result(text: String, error: bool) -> Value {
    json!({"content":[{"type":"text","text":text}],"isError":error})
}

fn call(name: &str, args: &Value) -> Result<Value, String> {
    let args = args.as_object().ok_or("Аргументы должны быть объектом")?;
    match name {
        "list_windows" if args.is_empty() => {
            let windows = platform::list()?;
            Ok(text_result(
                serde_json::to_string(&windows).map_err(|_| "Ошибка каталога окон")?,
                false,
            ))
        }
        "capture_window" if args.len() == 3 => {
            let handle = args
                .get("handle")
                .and_then(Value::as_str)
                .ok_or("Укажите handle")?;
            let handle =
                usize::from_str_radix(handle.strip_prefix("0x").ok_or("Некорректный handle")?, 16)
                    .map_err(|_| "Некорректный handle")?;
            let pid = args
                .get("pid")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .filter(|v| *v != 0)
                .ok_or("Некорректный PID")?;
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.len() <= 4096)
                .ok_or("Некорректный заголовок")?;
            let image = platform::capture(handle, pid, title)?;
            let (width, height) = (image.width(), image.height());
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 78)
                .encode_image(&image)
                .map_err(|_| "Не удалось закодировать снимок")?;
            if jpeg.len() > 600_000 {
                return Err("Снимок превышает лимит".into());
            }
            Ok(
                json!({"content":[{"type":"text","text":format!("{width} × {height} · выбранное окно")},{"type":"image","mimeType":"image/jpeg","data":STANDARD.encode(jpeg)}],"isError":false}),
            )
        }
        _ => Err("Неизвестный инструмент или некорректные аргументы".into()),
    }
}

pub fn serve() -> Result<(), String> {
    platform::init();
    let mut input = std::io::BufReader::new(std::io::stdin().lock());
    let mut output = std::io::stdout().lock();
    let mut negotiated = false;
    let mut initialized = false;
    loop {
        let mut line = Vec::new();
        let n = (&mut input)
            .take((LIMIT + 1) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|_| "Канал закрыт")?;
        if n == 0 {
            return Ok(());
        }
        if n > LIMIT || !line.ends_with(b"\n") {
            return Err("Запрос слишком большой".into());
        }
        let req: Value = serde_json::from_slice(&line).map_err(|_| "Некорректный JSON")?;
        if req["jsonrpc"] != "2.0" {
            return Err("Некорректный JSON-RPC".into());
        }
        let method = req["method"].as_str().unwrap_or("");
        let Some(id) = req.get("id") else {
            if method == "notifications/initialized" && negotiated {
                initialized = true;
            }
            continue;
        };
        let result = match method {
            "initialize" if !negotiated => {
                negotiated = true;
                let version = req["params"]["protocolVersion"]
                    .as_str()
                    .filter(|v| {
                        matches!(
                            *v,
                            "2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05"
                        )
                    })
                    .unwrap_or("2025-11-25");
                Ok(
                    json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":SERVER,"version":env!("CARGO_PKG_VERSION")}}),
                )
            }
            "ping" => Ok(json!({})),
            "tools/list" if initialized => Ok(json!({"tools":catalog()})),
            "tools/call" if initialized => {
                let args = req["params"]
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                Ok(call(req["params"]["name"].as_str().unwrap_or(""), &args)
                    .unwrap_or_else(|e| text_result(e, true)))
            }
            _ => Err("Capability not granted"),
        };
        let response = match result {
            Ok(value) => json!({"jsonrpc":"2.0","id":id,"result":value}),
            Err(message) => {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":message}})
            }
        };
        if response.to_string().len() > LIMIT {
            return Err("Ответ слишком большой".into());
        }
        writeln!(output, "{response}")
            .and_then(|_| output.flush())
            .map_err(|_| "Канал закрыт")?;
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{ffi::c_void, mem::size_of, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
            Gdi::*,
        },
        Storage::Xps::PrintWindow,
        UI::{
            HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            WindowsAndMessaging::*,
        },
    };
    pub fn init() {
        // This runs in the dedicated stdio process before any window APIs.
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }
    fn identity(hwnd: HWND) -> Option<(u32, String, bool)> {
        unsafe {
            if hwnd.is_null()
                || IsWindow(hwnd) == 0
                || IsWindowVisible(hwnd) == 0
                || GetAncestor(hwnd, GA_ROOT) != hwnd
            {
                return None;
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                size_of::<u32>() as u32,
            ) != 0
                || cloaked != 0
            {
                return None;
            }
            let mut title = [0u16; 1024];
            let len = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            if len <= 0 || len as usize >= title.len() - 1 {
                return None;
            }
            let mut pid = 0;
            if GetWindowThreadProcessId(hwnd, &mut pid) == 0 || pid == 0 {
                return None;
            }
            let title = String::from_utf16_lossy(&title[..len as usize]);
            if title.trim().is_empty() {
                return None;
            }
            Some((pid, title, IsIconic(hwnd) != 0))
        }
    }
    unsafe extern "system" fn enumerate(hwnd: HWND, param: LPARAM) -> i32 {
        let result = unsafe { &mut *(param as *mut Vec<Value>) };
        if let Some((pid, title, minimized)) = identity(hwnd) {
            result.push(json!({"handle":format!("0x{:x}",hwnd as usize),"pid":pid,"title":title,"minimized":minimized}));
        }
        i32::from(result.len() < 128)
    }
    pub fn list() -> Result<Vec<Value>, String> {
        let mut result = Vec::new();
        let ok =
            unsafe { EnumWindows(Some(enumerate), (&mut result as *mut Vec<Value>) as LPARAM) };
        if ok == 0 && result.len() < 128 {
            return Err("Не удалось получить список окон".into());
        }
        Ok(result)
    }
    struct Surface {
        hwnd: HWND,
        source: HDC,
        dest: HDC,
        bitmap: HBITMAP,
        old: HGDIOBJ,
    }
    impl Drop for Surface {
        fn drop(&mut self) {
            unsafe {
                if !self.old.is_null() {
                    SelectObject(self.dest, self.old);
                }
                if !self.bitmap.is_null() {
                    DeleteObject(self.bitmap);
                }
                if !self.dest.is_null() {
                    DeleteDC(self.dest);
                }
                if !self.source.is_null() {
                    ReleaseDC(self.hwnd, self.source);
                }
            }
        }
    }
    fn check(hwnd: HWND, pid: u32, title: &str) -> Result<(), String> {
        if !identity(hwnd).is_some_and(|(p, t, minimized)| p == pid && t == title && !minimized) {
            return Err("Окно изменилось, закрыто или свёрнуто. Обновите список.".into());
        }
        let mut affinity = 0;
        if unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) } == 0 || affinity != 0 {
            return Err("Не удалось подтвердить, что окно разрешено захватывать".into());
        }
        Ok(())
    }
    pub fn capture(handle: usize, pid: u32, title: &str) -> Result<image::DynamicImage, String> {
        let hwnd = handle as HWND;
        check(hwnd, pid, title)?;
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
            return Err("Границы окна недоступны".into());
        }
        let width = rect.right.saturating_sub(rect.left);
        let height = rect.bottom.saturating_sub(rect.top);
        if width <= 0
            || height <= 0
            || width > 4096
            || height > 4096
            || i64::from(width) * i64::from(height) > 12_000_000
        {
            return Err("Размер окна вне поддерживаемого диапазона".into());
        }
        let mut s = Surface {
            hwnd,
            source: unsafe { GetWindowDC(hwnd) },
            dest: null_mut(),
            bitmap: null_mut(),
            old: null_mut(),
        };
        if s.source.is_null() {
            return Err("Контекст окна недоступен".into());
        }
        s.dest = unsafe { CreateCompatibleDC(s.source) };
        if s.dest.is_null() {
            return Err("Не удалось создать контекст захвата".into());
        }
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = null_mut();
        s.bitmap =
            unsafe { CreateDIBSection(s.dest, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
        if s.bitmap.is_null() || bits.is_null() {
            return Err("Не удалось создать буфер снимка".into());
        }
        let old = unsafe { SelectObject(s.dest, s.bitmap) };
        if old.is_null() || old as isize == -1 {
            return Err("Не удалось выбрать буфер снимка".into());
        }
        s.old = old;
        // No screen-wide BitBlt fallback: never capture overlapping windows.
        if unsafe { PrintWindow(hwnd, s.dest, 2) } == 0 {
            return Err("Приложение не поддерживает захват окна".into());
        }
        unsafe {
            GdiFlush();
        }
        check(hwnd, pid, title)?;
        let mut after = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut after) } == 0
            || after.right.saturating_sub(after.left) != width
            || after.bottom.saturating_sub(after.top) != height
        {
            return Err("Размер окна изменился, повторите снимок".into());
        }
        let pixels = unsafe {
            std::slice::from_raw_parts(bits.cast::<u8>(), width as usize * height as usize * 4)
        };
        if pixels
            .chunks_exact(4)
            .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
        {
            return Err("Приложение вернуло пустой снимок".into());
        }
        let rgb: Vec<u8> = pixels
            .chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect();
        let image = image::RgbImage::from_raw(width as u32, height as u32, rgb)
            .ok_or("Некорректный снимок")?;
        let image = image::DynamicImage::ImageRgb8(image);
        Ok(if width > 1000 || height > 1000 {
            image.thumbnail(1000, 1000)
        } else {
            image
        })
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    pub fn init() {}
    pub fn list() -> Result<Vec<Value>, String> {
        Err("Доступно только в Windows".into())
    }
    pub fn capture(_: usize, _: u32, _: &str) -> Result<image::DynamicImage, String> {
        Err("Доступно только в Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_catalog_and_validation() {
        assert_eq!(catalog().as_array().unwrap().len(), 2);
        assert!(call("click", &json!({})).is_err());
        assert!(call("list_windows", &json!({"extra":1})).is_err());
        assert!(call(
            "capture_window",
            &json!({"handle":"0x0","pid":0,"title":"test"})
        )
        .is_err());
        assert!(call(
            "capture_window",
            &json!({"handle":"invalid","pid":1,"title":"test"})
        )
        .is_err());
    }
}

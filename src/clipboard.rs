use std::ptr::copy_nonoverlapping;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

const CF_UNICODETEXT: u32 = 13;
const MAX_PASTE_CHARS: usize = 512;

pub fn sanitize_pasted_text(raw: &str) -> String {
    let replaced: String = raw
        .chars()
        .map(|c| if matches!(c, '\r' | '\n' | '\t') { ' ' } else { c })
        .collect();
    replaced.trim().chars().take(MAX_PASTE_CHARS).collect()
}

pub fn read_text() -> Option<String> {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            if handle.0.is_null() {
                return None;
            }
            let hmem = HGLOBAL(handle.0);
            let ptr = GlobalLock(hmem) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 4096 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let decoded = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hmem);
            let clean = sanitize_pasted_text(&decoded);
            if clean.is_empty() {
                None
            } else {
                Some(clean)
            }
        })();
        let _ = CloseClipboard();
        result
    }
}

pub fn copy_text(text: &str) -> bool {
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = utf16.len() * std::mem::size_of::<u16>();

    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return false;
        }
        if EmptyClipboard().is_err() {
            let _ = CloseClipboard();
            return false;
        }

        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
            let _ = CloseClipboard();
            return false;
        };

        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            let _ = CloseClipboard();
            return false;
        }

        copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
        let _ = GlobalUnlock(hmem);

        let ok = SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0)).is_ok();
        if !ok {
            let _ = GlobalFree(hmem);
        }
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::sanitize_pasted_text;

    #[test]
    fn sanitizes_newlines_tabs_and_caps_length() {
        assert_eq!(sanitize_pasted_text("  150\t*\r\n4  "), "150 *  4");
        let long = "a".repeat(700);
        assert_eq!(sanitize_pasted_text(&long).len(), 512);
    }
}

use std::ptr::{copy_nonoverlapping, null_mut};

use sharescreen_proto::DisplayInfo;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, RGBQUAD, ReleaseDC, SRCCOPY,
    SelectObject,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

use crate::{CaptureError, CapturedFrame, bgra_to_rgba_rows};

const CF_UNICODETEXT_ID: u32 = 13;

pub fn capture_display(display: &DisplayInfo) -> Result<CapturedFrame, CaptureError> {
    let width = i32::try_from(display.width.max(1)).unwrap_or(1920);
    let height = i32::try_from(display.height.max(1)).unwrap_or(1080);

    // SAFETY: `GetDC(null_mut())` 获取整个虚拟桌面设备上下文，配合 `ReleaseDC` 成对释放。
    let screen_dc = unsafe { GetDC(null_mut()) };
    if screen_dc.is_null() {
        return Err(CaptureError::Failed("GetDC 失败".to_owned()));
    }

    // SAFETY: 基于 `screen_dc` 创建兼容内存 DC 与位图，并在返回前清理全部 GDI 句柄。
    let result = unsafe {
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(null_mut(), screen_dc);
            return Err(CaptureError::Failed("CreateCompatibleDC 失败".to_owned()));
        }
        let bmp = CreateCompatibleBitmap(screen_dc, width, height);
        if bmp.is_null() {
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);
            return Err(CaptureError::Failed(
                "CreateCompatibleBitmap 失败".to_owned(),
            ));
        }
        let prev = SelectObject(mem_dc, bmp);
        let blt_ok = windows_sys::Win32::Graphics::Gdi::BitBlt(
            mem_dc,
            0,
            0,
            width,
            height,
            screen_dc,
            display.origin_x,
            display.origin_y,
            SRCCOPY | CAPTUREBLT,
        );

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };

        let w_usize = usize::try_from(width).unwrap_or(0);
        let h_usize = usize::try_from(height).unwrap_or(0);
        let mut bgra = vec![0u8; w_usize * h_usize * 4];
        let lines = if blt_ok != 0 {
            GetDIBits(
                mem_dc,
                bmp,
                0,
                u32::try_from(height).unwrap_or(0),
                bgra.as_mut_ptr().cast(),
                &raw mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };

        SelectObject(mem_dc, prev);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
        ReleaseDC(null_mut(), screen_dc);

        if blt_ok == 0 || lines == 0 {
            Err(CaptureError::Failed("BitBlt/GetDIBits 抓屏失败".to_owned()))
        } else {
            let rgba = bgra_to_rgba_rows(&bgra, w_usize, h_usize, w_usize * 4);
            Ok(CapturedFrame {
                width: display.width.max(1),
                height: display.height.max(1),
                rgba,
            })
        }
    };

    result
}

pub fn read_clipboard_text() -> Option<String> {
    // SAFETY: 打开系统剪贴板读取 `CF_UNICODETEXT` 并在退出前关闭。
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT_ID);
        let text = if handle.is_null() {
            None
        } else {
            let ptr = GlobalLock(handle).cast::<u16>();
            if ptr.is_null() {
                None
            } else {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 1_048_576 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let decoded = String::from_utf16_lossy(slice);
                GlobalUnlock(handle);
                Some(decoded)
            }
        };
        CloseClipboard();
        text
    }
}

pub fn write_clipboard_text(text: &str) -> Result<(), CaptureError> {
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = utf16.len() * size_of::<u16>();

    // SAFETY: 分配可移动全局内存写入 UTF-16 文本并交给系统剪贴板接管。
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return Err(CaptureError::Failed("OpenClipboard 失败".to_owned()));
        }
        if EmptyClipboard() == 0 {
            CloseClipboard();
            return Err(CaptureError::Failed("EmptyClipboard 失败".to_owned()));
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            CloseClipboard();
            return Err(CaptureError::Failed("GlobalAlloc 失败".to_owned()));
        }
        let dst = GlobalLock(hmem).cast::<u16>();
        if dst.is_null() {
            CloseClipboard();
            return Err(CaptureError::Failed("GlobalLock 失败".to_owned()));
        }
        copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT_ID, hmem).is_null() {
            CloseClipboard();
            return Err(CaptureError::Failed("SetClipboardData 失败".to_owned()));
        }
        CloseClipboard();
    }
    Ok(())
}

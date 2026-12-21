use std::sync::{Mutex, OnceLock};

use sharescreen_proto::DisplayInfo;

use crate::{CaptureError, CapturedFrame};

static CLIPBOARD_STUB: OnceLock<Mutex<String>> = OnceLock::new();

pub fn capture_display(display: &DisplayInfo) -> Result<CapturedFrame, CaptureError> {
    let w = display.width.clamp(320, 1280);
    let h = display.height.clamp(240, 720);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for (idx, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        px[0] = ((idx % w as usize) * 255 / w as usize) as u8;
        px[1] = 80;
        px[2] = 160;
        px[3] = 255;
    }
    Ok(CapturedFrame {
        width: w,
        height: h,
        rgba,
    })
}

pub fn read_clipboard_text() -> Option<String> {
    CLIPBOARD_STUB
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .ok()
        .map(|s| s.clone())
        .filter(|s| !s.is_empty())
}

pub fn write_clipboard_text(text: &str) -> Result<(), CaptureError> {
    if let Ok(mut guard) = CLIPBOARD_STUB
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
    {
        *guard = text.to_owned();
    }
    Ok(())
}

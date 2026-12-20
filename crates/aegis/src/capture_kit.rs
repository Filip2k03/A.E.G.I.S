//! On-demand ScreenCaptureKit shots for the brain process.
//!
//! The menu-bar app is the Screen Recording permission owner. This module runs
//! inside the `aegis` helper, which has its own code signature, so it is not
//! the default. Set `AEGIS_CAPTURE_BACKEND=screencapturekit` after that helper
//! itself has been allowed and relaunched.
//!
//! Frames are one-shot BGRA, copied into a reused buffer, then encoded as PNG.
//! A live stream can avoid the copy: `CMSampleBuffer::pixel_buffer().io_surface()`
//! is already a Metal-backed IOSurface. This path does not start a stream.

use std::cell::RefCell;
use std::io::Cursor;

use screencapturekit::prelude::*;
use screencapturekit::screenshot_manager::{CGImageExt, SCScreenshotManager};

thread_local! {
    static BGRA: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static RGBA: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// True only when a future stream handler pins an IOSurface for Metal.
/// One-shot screenshots copy pixels instead.
pub fn iosurface_zero_copy_enabled() -> bool {
    false
}

pub fn capture_png(scope: &str) -> Result<Vec<u8>, String> {
    let content = SCShareableContent::get().map_err(|err| err.to_string())?;
    let display = content
        .displays()
        .into_iter()
        .next()
        .ok_or_else(|| "No display is available.".to_string())?;
    let filter = SCContentFilter::create()
        .with_display(&display)
        .with_excluding_windows(&[])
        .build()
        .map_err(|err| err.to_string())?;
    let (width, height) = fit(display.width(), display.height());
    let config = SCStreamConfiguration::new()
        .with_width(width)
        .with_height(height)
        .with_pixel_format(PixelFormat::BGRA)
        .with_shows_cursor(false)
        .with_queue_depth(1);
    let _scope = scope;
    let image = SCScreenshotManager::capture_image(&filter, &config).map_err(|err| err.to_string())?;
    let frame_w = image.width();
    let frame_h = image.height();
    let bgra_len = frame_w.saturating_mul(frame_h).saturating_mul(4);
    if bgra_len == 0 || bgra_len > 24_000_000 {
        return Err("Screenshot frame is empty or too large.".into());
    }
    BGRA.with(|slot| {
        let mut bgra = slot.borrow_mut();
        bgra.resize(bgra_len, 0);
        let written = image.bgra_data_into(&mut bgra).map_err(|err| err.to_string())?;
        if written < bgra_len {
            return Err("Screenshot buffer was short.".into());
        }
        RGBA.with(|rgba_slot| encode_png(&bgra[..bgra_len], &mut rgba_slot.borrow_mut(), frame_w, frame_h))
    })
}

fn fit(width: u32, height: u32) -> (u32, u32) {
    let width = width.max(1);
    let height = height.max(1);
    let scale = (1440.0 / f64::from(width))
        .min(900.0 / f64::from(height))
        .min(1.0);
    let next_w = (f64::from(width) * scale).round().clamp(1.0, 1440.0) as u32;
    let next_h = (f64::from(height) * scale).round().clamp(1.0, 900.0) as u32;
    (next_w, next_h)
}

fn encode_png(bgra: &[u8], rgba: &mut Vec<u8>, width: usize, height: usize) -> Result<Vec<u8>, String> {
    let pixels = width.saturating_mul(height).saturating_mul(4);
    if bgra.len() < pixels || width > 4096 || height > 4096 {
        return Err("Screenshot dimensions are not usable.".into());
    }
    rgba.clear();
    rgba.resize(pixels, 0);
    for index in (0..pixels).step_by(4) {
        rgba[index] = bgra[index + 2];
        rgba[index + 1] = bgra[index + 1];
        rgba[index + 2] = bgra[index];
        rgba[index + 3] = bgra[index + 3];
    }
    let mut encoded = Vec::with_capacity(pixels / 4);
    let mut encoder = png::Encoder::new(Cursor::new(&mut encoded), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|err| err.to_string())?;
    writer.write_image_data(rgba).map_err(|err| err.to_string())?;
    drop(writer);
    Ok(encoded)
}

//! The launcher's icon set, made from the customer's icon option (a square PNG of at least 256x256).

use super::BuildError;
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::imageops::FilterType;
use image::{DynamicImage, ExtendedColorType};
use std::path::{Path, PathBuf};

/// Sizes inside `icon.ico`: the window, taskbar, Explorer and installer icons.
pub const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// PNGs Tauri lists in `bundle.icon` (file name, size). `icon.png` keeps the source size.
const PNG_SIZES: [(&str, u32); 3] = [
    ("32x32.png", 32),
    ("128x128.png", 128),
    ("128x128@2x.png", 256),
];

/// `bundle.icon` for a Windows build, relative to `src-tauri/`.
pub const BUNDLE_ICONS: [&str; 4] = [
    "icons/32x32.png",
    "icons/128x128.png",
    "icons/128x128@2x.png",
    "icons/icon.ico",
];

fn failed(what: &Path, e: impl std::fmt::Display) -> BuildError {
    BuildError::failed(format!("icons: {}: {e}", what.display()))
}

/// Write `icon.png`, the [`PNG_SIZES`] PNGs and `icon.ico` into `out`; returns the files written.
pub fn make_icons(src: &Path, out: &Path) -> Result<Vec<PathBuf>, BuildError> {
    std::fs::create_dir_all(out).map_err(|e| failed(out, e))?;
    let im = DynamicImage::ImageRgba8(image::open(src).map_err(|e| failed(src, e))?.into_rgba8());
    let mut written = Vec::new();
    let save =
        |img: &DynamicImage, path: PathBuf, written: &mut Vec<PathBuf>| -> Result<(), BuildError> {
            img.save_with_format(&path, image::ImageFormat::Png)
                .map_err(|e| failed(&path, e))?;
            written.push(path);
            Ok(())
        };
    save(&im, out.join("icon.png"), &mut written)?;
    for (name, size) in PNG_SIZES {
        save(
            &im.resize_exact(size, size, FilterType::Lanczos3),
            out.join(name),
            &mut written,
        )?;
    }
    let frames = ICO_SIZES
        .iter()
        .map(|&s| {
            let rgba = im.resize_exact(s, s, FilterType::Lanczos3).into_rgba8();
            IcoFrame::as_png(rgba.as_raw(), s, s, ExtendedColorType::Rgba8)
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| failed(src, e))?;
    let ico = out.join("icon.ico");
    let file = std::fs::File::create(&ico).map_err(|e| failed(&ico, e))?;
    IcoEncoder::new(std::io::BufWriter::new(file))
        .encode_images(&frames)
        .map_err(|e| failed(&ico, e))?;
    written.push(ico);
    Ok(written)
}

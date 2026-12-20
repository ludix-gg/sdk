//! The native splash's picture: after `generate.mjs`, the baked config's `splash.image` (a png, jpeg or webp in the
//! staged template) becomes `src-tauri/splash.png`, RGBA, fitted in [`MAX`] (never enlarged), which the launcher embeds
//! (`ludix_launcher::run_with_splash`). Fitting it here keeps the launcher small and its start fast: it only decodes a
//! modest PNG. Without `splash.image` the file is left as the template wrote it (empty: no native splash).

use super::BuildError;
use image::imageops::FilterType;
use serde_json::Value;
use std::path::{Component, Path};

/// The largest picture kept: 2× the floating splash's 640×400 logical box, so it stays sharp at 200% scaling.
pub const MAX: (u32, u32) = (1280, 800);

/// Write `src-tauri/splash.png` in `stage_dir` from the staged baked config's `splash.image`. Returns whether it did.
pub fn write_splash_png(stage_dir: &Path) -> Result<bool, BuildError> {
    let tauri = stage_dir.join("src-tauri");
    let baked_path = tauri.join("launcher.config.json");
    let baked: Value = match std::fs::read_to_string(&baked_path) {
        Ok(t) => serde_json::from_str(&t).map_err(|e| {
            BuildError::failed(format!("stage: cannot parse {}: {e}", baked_path.display()))
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => {
            return Err(BuildError::failed(format!(
                "stage: cannot read {}: {e}",
                baked_path.display()
            )))
        }
    };
    let Some(rel) = baked["splash"]["image"].as_str() else {
        return Ok(false);
    };
    let rel_path = Path::new(rel);
    if rel_path.is_absolute()
        || rel_path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(BuildError::failed(format!(
            "stage: splash.image {rel:?} must be a relative path inside the template"
        )));
    }
    let src = stage_dir.join(rel_path);
    let img = image::open(&src).map_err(|e| {
        BuildError::failed(format!(
            "stage: the splash picture {} could not be read: {e}",
            src.display()
        ))
    })?;
    let (w, h) = fit(img.width(), img.height());
    let img = if (w, h) == (img.width(), img.height()) {
        img
    } else {
        img.resize_exact(w, h, FilterType::Lanczos3)
    };
    let out = tauri.join("splash.png");
    image::DynamicImage::ImageRgba8(img.into_rgba8())
        .save_with_format(&out, image::ImageFormat::Png)
        .map_err(|e| BuildError::failed(format!("stage: cannot write {}: {e}", out.display())))?;
    Ok(true)
}

/// The largest size with `w`:`h`'s aspect inside [`MAX`], never larger than `w`×`h`; at least 1×1.
fn fit(w: u32, h: u32) -> (u32, u32) {
    let s = (MAX.0 as f64 / w as f64)
        .min(MAX.1 as f64 / h as f64)
        .min(1.0);
    (
        ((w as f64 * s).round() as u32).max(1),
        ((h as f64 * s).round() as u32).max(1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};

    fn stage(baked: Value) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("src-tauri")).unwrap();
        std::fs::create_dir_all(d.path().join("src/generated/assets")).unwrap();
        std::fs::write(
            d.path().join("src-tauri/launcher.config.json"),
            baked.to_string(),
        )
        .unwrap();
        std::fs::write(d.path().join("src-tauri/splash.png"), b"").unwrap();
        d
    }

    fn picture(dir: &Path, name: &str, w: u32, h: u32, format: ImageFormat) {
        let img = RgbaImage::from_fn(w, h, |x, _| {
            Rgba([200, 100, 50, if x == 0 { 0 } else { 255 }])
        });
        let img = image::DynamicImage::ImageRgba8(img);
        let img = if format == ImageFormat::Jpeg {
            image::DynamicImage::ImageRgb8(img.into_rgb8())
        } else {
            img
        };
        img.save_with_format(dir.join("src/generated/assets").join(name), format)
            .unwrap();
    }

    fn out(dir: &Path) -> image::RgbaImage {
        image::open(dir.join("src-tauri/splash.png"))
            .unwrap()
            .into_rgba8()
    }

    #[test]
    fn png_keeps_its_size_and_transparency() {
        let d =
            stage(serde_json::json!({"splash": {"image": "src/generated/assets/splashImage.png"}}));
        picture(d.path(), "splashImage.png", 806, 443, ImageFormat::Png);
        assert!(write_splash_png(d.path()).unwrap());
        let img = out(d.path());
        assert_eq!(img.dimensions(), (806, 443));
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert_eq!(img.get_pixel(5, 0).0, [200, 100, 50, 255]);
    }

    #[test]
    fn big_pictures_are_fitted_and_jpeg_and_webp_are_read() {
        let d =
            stage(serde_json::json!({"splash": {"image": "src/generated/assets/splashImage.jpg"}}));
        picture(d.path(), "splashImage.jpg", 2560, 1000, ImageFormat::Jpeg);
        assert!(write_splash_png(d.path()).unwrap());
        assert_eq!(out(d.path()).dimensions(), (1280, 500));
        let d = stage(
            serde_json::json!({"splash": {"image": "src/generated/assets/splashImage.webp"}}),
        );
        picture(d.path(), "splashImage.webp", 300, 2000, ImageFormat::WebP);
        assert!(write_splash_png(d.path()).unwrap());
        assert_eq!(out(d.path()).dimensions(), (120, 800));
    }

    #[test]
    fn without_a_splash_image_the_file_is_left_alone() {
        for baked in [
            serde_json::json!({}),
            serde_json::json!({"splash": {"style": "window"}}),
        ] {
            let d = stage(baked);
            assert!(!write_splash_png(d.path()).unwrap());
            assert_eq!(
                std::fs::read(d.path().join("src-tauri/splash.png")).unwrap(),
                b""
            );
        }
        let empty = tempfile::tempdir().unwrap();
        assert!(
            !write_splash_png(empty.path()).unwrap(),
            "no baked config (a plain SDK project)"
        );
    }

    #[test]
    fn refuses_paths_outside_the_template_and_unreadable_pictures() {
        for rel in ["../x.png", "/x.png", "C:\\x.png", "src/../../x.png"] {
            let d = stage(serde_json::json!({"splash": {"image": rel}}));
            assert!(write_splash_png(d.path()).is_err(), "{rel}");
        }
        let d = stage(serde_json::json!({"splash": {"image": "src/generated/assets/missing.png"}}));
        assert!(write_splash_png(d.path()).is_err());
        std::fs::write(
            d.path().join("src/generated/assets/missing.png"),
            b"not a picture",
        )
        .unwrap();
        assert!(write_splash_png(d.path()).is_err());
    }
}

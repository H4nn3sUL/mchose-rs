//! Embed docs/icon.png into the Windows executables and emit a 32x32 tray icon.
//!
//! winresource needs an .ico. The PNG is converted here so the repo keeps one
//! source image. The tray pixels are written as Rust so the GUI does not ship
//! an image decoder.

use image::ImageEncoder;
use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let png = manifest.join("docs").join("icon.png");
    println!("cargo:rerun-if-changed={}", png.display());

    let img = image::open(&png)
        .unwrap_or_else(|e| panic!("failed to open {}: {e}", png.display()))
        .to_rgba8();
    let square = image::imageops::resize(
        &img,
        256,
        256,
        image::imageops::FilterType::Lanczos3,
    );
    let tray = image::imageops::resize(
        &img,
        32,
        32,
        image::imageops::FilterType::Lanczos3,
    );
    // Title bar and taskbar scale this. 32px of the photo is an unreadable blob.
    let window = image::imageops::resize(
        &img,
        128,
        128,
        image::imageops::FilterType::Lanczos3,
    );

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let ico_path = out_dir.join("icon.ico");
    {
        let file = fs::File::create(&ico_path).expect("create icon.ico");
        let encoder = image::codecs::ico::IcoEncoder::new(file);
        encoder
            .write_image(
                square.as_raw(),
                square.width(),
                square.height(),
                image::ExtendedColorType::Rgba8,
            )
            .expect("encode icon.ico");
    }

    let tray_rs = format!(
        "pub const TRAY_ICON_W: u32 = 32;\npub const TRAY_ICON_H: u32 = 32;\npub static TRAY_ICON_RGBA: &[u8] = &{:?};\npub const WINDOW_ICON_W: u32 = 128;\npub const WINDOW_ICON_H: u32 = 128;\npub static WINDOW_ICON_RGBA: &[u8] = &{:?};\n",
        tray.as_raw(),
        window.as_raw()
    );
    fs::write(out_dir.join("tray_icon.rs"), tray_rs).expect("write tray_icon.rs");

    embed_windows_icon(&ico_path);
}

fn embed_windows_icon(ico_path: &PathBuf) {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().expect("icon path is utf-8"));
        res.compile()
            .unwrap_or_else(|e| panic!("embedding the Windows icon failed: {e}"));
    }
    #[cfg(not(windows))]
    {
        let _ = ico_path;
    }
}

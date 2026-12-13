//! Embeds the rustpad logo into rustpad.exe as a Windows icon resource, so the
//! taskbar, Explorer, Start menu and shortcuts show it (not just the title bar).

#[path = "src/icon.rs"]
mod icon;

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = out.join("rustpad.ico");
    std::fs::write(&ico, make_ico(&[16, 20, 24, 32, 40, 48, 64, 256])).unwrap();

    let rc = out.join("rustpad.rc");
    let ico_path = ico.display().to_string().replace('\\', "\\\\");
    std::fs::write(&rc, format!("1 ICON \"{ico_path}\"\n")).unwrap();
    embed_resource::compile(&rc, embed_resource::NONE)
        .manifest_required()
        .unwrap();
}

/// Build a .ico file holding the logo at each size, as 32-bit BMP images.
fn make_ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| bmp_entry(s)).collect();

    let mut ico = Vec::new();
    // ICONDIR: reserved, type 1 = icon, image count.
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&(sizes.len() as u16).to_le_bytes());

    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&size, data) in sizes.iter().zip(&images) {
        // ICONDIRENTRY: width/height (0 means 256), colours, reserved,
        // planes, bits per pixel, data size, data offset.
        let dim = if size >= 256 { 0 } else { size as u8 };
        ico.extend_from_slice(&[dim, dim, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for data in images {
        ico.extend_from_slice(&data);
    }
    ico
}

/// One icon image: BITMAPINFOHEADER + bottom-up BGRA pixels + AND mask.
fn bmp_entry(size: u32) -> Vec<u8> {
    let rgba = icon::rgba(size);
    let mask_row = size.div_ceil(32) * 4; // 1 bit per pixel, rows padded to 4 bytes
    let mut d = Vec::new();
    d.extend_from_slice(&40u32.to_le_bytes()); // header size
    d.extend_from_slice(&(size as i32).to_le_bytes()); // width
    d.extend_from_slice(&(size as i32 * 2).to_le_bytes()); // height: colour + mask
    d.extend_from_slice(&1u16.to_le_bytes()); // planes
    d.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    d.extend_from_slice(&[0; 24]); // compression, sizes, resolution, palette: all 0

    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            d.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    // AND mask all zero: transparency comes from the alpha channel.
    d.extend(std::iter::repeat_n(0u8, (mask_row * size) as usize));
    d
}

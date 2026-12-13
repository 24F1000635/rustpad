//! The rustpad logo, drawn in code so no image files or decoders are needed.
//! Used twice: by `build.rs` to make the .ico embedded in rustpad.exe
//! (taskbar, Explorer, shortcuts), and by the app for its window icon.
//!
//! Design: a dark rounded square with three "text lines", the first one
//! blue like a Markdown heading.

const BG: [u8; 3] = [40, 44, 52];
const HEADING: [u8; 3] = [97, 175, 239];
const LINE: [u8; 3] = [220, 223, 228];

/// RGBA pixels (row-major, top row first) of the logo at `size` x `size`.
pub fn rgba(size: u32) -> Vec<u8> {
    // Average 4x4 samples per pixel so small sizes stay smooth.
    const SS: u32 = 4;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    // Map the sample into the 64x64 design space.
                    let u = (x as f32 + (sx as f32 + 0.5) / SS as f32) * 64.0 / size as f32;
                    let v = (y as f32 + (sy as f32 + 0.5) / SS as f32) * 64.0 / size as f32;
                    if let Some(c) = sample(u, v) {
                        // Premultiplied accumulation.
                        for i in 0..3 {
                            acc[i] += c[i] as f32;
                        }
                        acc[3] += 1.0;
                    }
                }
            }
            let n = (SS * SS) as f32;
            let a = acc[3] / n;
            let px = if acc[3] > 0.0 {
                [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3]]
            } else {
                [0.0; 3]
            };
            out.extend_from_slice(&[px[0] as u8, px[1] as u8, px[2] as u8, (a * 255.0).round() as u8]);
        }
    }
    out
}

/// Colour at a point of the 64x64 design, or None outside the shape.
fn sample(u: f32, v: f32) -> Option<[u8; 3]> {
    const RADIUS: f32 = 14.0;
    let cx = u.clamp(RADIUS, 64.0 - RADIUS);
    let cy = v.clamp(RADIUS, 64.0 - RADIUS);
    if (u - cx).powi(2) + (v - cy).powi(2) > RADIUS * RADIUS {
        return None;
    }
    let bar = |top: f32, right: f32| (top..top + 6.0).contains(&v) && (14.0..right).contains(&u);
    Some(if bar(16.0, 50.0) {
        HEADING
    } else if bar(29.0, 44.0) || bar(42.0, 50.0) {
        LINE
    } else {
        BG
    })
}

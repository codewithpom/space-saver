//! Draws the treemap into one image, so the map costs one element however many tiles it has.

use contracts::Tile;
use slint::{Rgba8Pixel, SharedPixelBuffer};

fn tile_color(tile: &Tile) -> [u8; 4] {
    if tile.is_dir {
        // Open folders are a soft panel that lets the window's gradient show.
        return if tile.expanded { [52, 30, 96, 92] } else { [104, 94, 190, 255] };
    }
    let extension = tile.name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "mp4" | "mkv" | "mov" | "avi" | "mp3" | "wav" | "jpg" | "jpeg" | "png" | "gif" | "webp" => [143, 92, 240, 255],
        "rs" | "js" | "ts" | "tsx" | "py" | "c" | "cpp" | "h" | "java" | "json" | "go" => [22, 163, 116, 255],
        "zip" | "7z" | "rar" | "gz" | "tar" | "iso" | "jar" | "cab" | "msi" => [234, 72, 134, 255],
        "pdf" | "doc" | "docx" | "txt" | "md" | "xls" | "xlsx" | "csv" => [14, 154, 190, 255],
        "exe" | "dll" | "sys" | "lib" | "rlib" | "pdb" | "so" | "obj" | "o" => [63, 112, 232, 255],
        _ => [120, 116, 170, 255],
    }
}

/// Premultiplied "over".
fn blend(under: &mut Rgba8Pixel, color: [u8; 4], coverage: f32) {
    let alpha = f32::from(color[3]) / 255.0 * coverage;
    let keep = 1.0 - alpha;
    let mix = |over: u8, below: u8| (f32::from(over) * alpha + f32::from(below) * keep + 0.5) as u8;
    *under = Rgba8Pixel {
        r: mix(color[0], under.r),
        g: mix(color[1], under.g),
        b: mix(color[2], under.b),
        a: mix(255, under.a),
    };
}

/// `scale` is physical pixels per logical pixel; tiles are in physical pixels.
pub fn draw(tiles: &[Tile], width: u32, height: u32, scale: f32) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let pixels = buffer.make_mut_slice();
    pixels.fill(Rgba8Pixel { r: 0, g: 0, b: 0, a: 0 });
    for tile in tiles.iter().filter(|t| t.depth > 0) {
        let gap = scale;
        let (left, top) = (tile.x + gap, tile.y + gap);
        let (right, bottom) = (tile.x + tile.w - gap, tile.y + tile.h - gap);
        if right - left < 1.0 || bottom - top < 1.0 {
            continue;
        }
        let radius = (7.0 * scale).min((right - left) / 4.0).min((bottom - top) / 4.0);
        let color = tile_color(tile);
        for y in (top.max(0.0) as u32)..(bottom.ceil() as u32).min(height) {
            let center_y = y as f32 + 0.5;
            let down = ((center_y - top) / (bottom - top)).clamp(0.0, 1.0);
            // A light top edge fading down gives the leaf tiles some depth.
            let lift = if tile.is_dir { 0.0 } else { 38.0 * (1.0 - down) };
            let shade = [
                (f32::from(color[0]) + lift).min(255.0) as u8,
                (f32::from(color[1]) + lift).min(255.0) as u8,
                (f32::from(color[2]) + lift).min(255.0) as u8,
                color[3],
            ];
            let from_y = (top + radius - center_y).max(center_y - (bottom - radius)).max(0.0);
            for x in (left.max(0.0) as u32)..(right.ceil() as u32).min(width) {
                let center_x = x as f32 + 0.5;
                let from_x = (left + radius - center_x).max(center_x - (right - radius)).max(0.0);
                let coverage = if from_x > 0.0 && from_y > 0.0 {
                    (radius - from_x.hypot(from_y) + 0.5).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                if coverage > 0.0
                    && let Some(pixel) = pixels.get_mut((y * width + x) as usize)
                {
                    blend(pixel, shade, coverage);
                }
            }
        }
    }
    buffer
}

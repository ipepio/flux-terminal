//! Primitivas de píxeles sobre la superficie `0x00RRGGBB`.

use cosmic_text::Color;

use super::colors::packed;

/// Mezcla src-over de un píxel de glifos (premultiplicado por su alpha) sobre
/// la superficie; descarta coordenadas fuera de límites sin pánico.
pub fn blend_pixel(surface: &mut [u32], width: u32, height: u32, x: i32, y: i32, pixel: Color) {
    if x < 0 || y < 0 {
        return;
    }
    let (ux, uy) = (x as u32, y as u32);
    if ux >= width || uy >= height {
        return;
    }
    let Some(dst) = surface.get_mut((uy * width + ux) as usize) else {
        return;
    };
    let a = pixel.a() as u32;
    if a == 0 {
        return;
    }
    let inv = 255 - a;
    let over = |src: u32, base: u32| (src * a + base * inv) / 255;
    let r = over(pixel.r() as u32, (*dst >> 16) & 0xFF);
    let g = over(pixel.g() as u32, (*dst >> 8) & 0xFF);
    let b = over(pixel.b() as u32, *dst & 0xFF);
    // Byte alto siempre 0, como exige softbuffer.
    *dst = (r << 16) | (g << 8) | b;
}

/// Relleno src-over de un rectángulo, recortado a la superficie (cubre el
/// borde derecho sin desbordar).
#[allow(clippy::too_many_arguments)]
pub fn fill_rect(
    surface: &mut [u32],
    width: u32,
    height: u32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    color: Color,
) {
    let x0 = x0.max(0);
    let y0 = y0.max(0);
    let x1 = x1.min(width as i32);
    let y1 = y1.min(height as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let packed = packed(color);
    for y in y0..y1 {
        let row = y as usize * width as usize;
        surface[row + x0 as usize..row + x1 as usize].fill(packed);
    }
}

/// Oscurece un rectángulo mezclando negro con el alpha dado (0..=255) sobre
/// el framebuffer (backdrop del modal); recortado a la superficie sin
/// pánico.
#[allow(clippy::too_many_arguments)]
pub fn dim_rect(
    surface: &mut [u32],
    width: u32,
    height: u32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    alpha: u8,
) {
    let x0 = x0.max(0);
    let y0 = y0.max(0);
    let x1 = x1.min(width as i32);
    let y1 = y1.min(height as i32);
    if alpha == 0 || x1 <= x0 || y1 <= y0 {
        return;
    }
    let inv = 255 - alpha as u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let Some(pixel) = surface.get_mut((y * width as i32 + x) as usize) else {
                continue;
            };
            let r = ((*pixel >> 16) & 0xFF) * inv / 255;
            let g = ((*pixel >> 8) & 0xFF) * inv / 255;
            let b = (*pixel & 0xFF) * inv / 255;
            *pixel = (r << 16) | (g << 8) | b;
        }
    }
}

pub fn clear_surface(pixels: &mut [u32], color: Color) {
    pixels.fill(packed(color));
}

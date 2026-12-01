//! Small image helpers: float RGBA images (as the art tools work on them), PNG in and out,
//! and antialiased shapes for the art this patch draws itself.

use image::{ImageBuffer, ImageFormat, Luma, Rgba, RgbaImage};
use std::io::Cursor;

/// An RGBA image with float channels 0..255, row by row.
#[derive(Clone)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[f32; 4]>,
}

impl Img {
    pub fn new(w: usize, h: usize) -> Img {
        Img { w, h, px: vec![[0.0; 4]; w * h] }
    }

    pub fn at(&self, x: usize, y: usize) -> [f32; 4] {
        self.px[y * self.w + x]
    }

    pub fn set(&mut self, x: usize, y: usize, v: [f32; 4]) {
        self.px[y * self.w + x] = v;
    }

    /// Decode a PNG or JPEG to RGBA.
    pub fn decode(data: &[u8]) -> Result<Img, String> {
        let im = image::load_from_memory(data).map_err(|e| e.to_string())?.to_rgba8();
        let (w, h) = (im.width() as usize, im.height() as usize);
        let px = im.pixels().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]).collect();
        Ok(Img { w, h, px })
    }

    /// Rounded (half to even, as numpy), clipped to 0..255, as a PNG.
    pub fn png(&self) -> Vec<u8> {
        let mut out = RgbaImage::new(self.w as u32, self.h as u32);
        for (i, p) in out.pixels_mut().enumerate() {
            let v = self.px[i];
            *p = Rgba([byte(v[0]), byte(v[1]), byte(v[2]), byte(v[3])]);
        }
        png_rgba(&out)
    }
}

pub fn byte(v: f32) -> u8 {
    v.clamp(0.0, 255.0).round_ties_even() as u8
}

pub fn png_rgba(im: &RgbaImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    im.write_to(&mut out, ImageFormat::Png).expect("PNG encoding cannot fail in memory");
    out.into_inner()
}

/// Coverage of a pixel by a rounded rectangle (x0, y0, x1, y1 inclusive, as PIL), from
/// the distance to its edge: 1 inside, 0 outside, a soft step across the edge.
fn rounded_sd(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = (x0 + x1 + 1.0) / 2.0;
    let cy = (y0 + y1 + 1.0) / 2.0;
    let hw = (x1 - x0 + 1.0) / 2.0 - r;
    let hh = (y1 - y0 + 1.0) / 2.0 - r;
    let dx = ((px - cx).abs() - hw).max(0.0);
    let dy = ((py - cy).abs() - hh).max(0.0);
    let outside = (dx * dx + dy * dy).sqrt() - r;
    let inside = ((px - cx).abs() - hw - r).max((py - cy).abs() - hh - r).min(0.0);
    if dx > 0.0 || dy > 0.0 { outside } else { inside }
}

/// A rounded rectangle filling the whole image, with an outline `width` pixels wide drawn
/// inside its edge (as PIL's rounded_rectangle).
pub fn rounded_box(w: u32, h: u32, radius: f32, fill: [u8; 4], outline: [u8; 4], width: f32) -> RgbaImage {
    let mut im = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let d = rounded_sd(x as f32 + 0.5, y as f32 + 0.5, 0.0, 0.0, w as f32 - 1.0, h as f32 - 1.0, radius);
            let shape = (0.5 - d).clamp(0.0, 1.0);
            let ring = (0.5 - d).clamp(0.0, 1.0) * (d + width + 0.5).clamp(0.0, 1.0);
            let fill_a = fill[3] as f32 / 255.0 * shape;
            let line_a = outline[3] as f32 / 255.0 * ring;
            let a = line_a + fill_a * (1.0 - line_a);
            let mix = |c: usize| {
                if a <= 0.0 { 0.0 } else { (outline[c] as f32 * line_a + fill[c] as f32 * fill_a * (1.0 - line_a)) / a }
            };
            im.put_pixel(x, y, Rgba([mix(0) as u8, mix(1) as u8, mix(2) as u8, (a * 255.0).round() as u8]));
        }
    }
    im
}

/// A grey image (for masks).
pub type Gray = ImageBuffer<Luma<u8>, Vec<u8>>;

/// Is (x, y) inside the ellipse in the box (x0, y0, x1, y1)?
pub fn in_ellipse(x: f32, y: f32, b: [f32; 4]) -> bool {
    let cx = (b[0] + b[2]) / 2.0;
    let cy = (b[1] + b[3]) / 2.0;
    let rx = (b[2] - b[0]) / 2.0;
    let ry = (b[3] - b[1]) / 2.0;
    if rx <= 0.0 || ry <= 0.0 {
        return false;
    }
    let u = (x - cx) / rx;
    let v = (y - cy) / ry;
    u * u + v * v <= 1.0
}

/// Angle of (x, y) around the box's middle, in degrees clockwise from 3 o'clock (as PIL).
pub fn angle_in(x: f32, y: f32, b: [f32; 4]) -> f32 {
    let cx = (b[0] + b[2]) / 2.0;
    let cy = (b[1] + b[3]) / 2.0;
    let a = (y - cy).atan2(x - cx).to_degrees();
    if a < 0.0 { a + 360.0 } else { a }
}

//! Annotations. Each finished mark is rasterized once into its own small bitmap, in the
//! frozen frame's pixels. The overlay shows those bitmaps and the export blends the very
//! same ones, so what is saved is what was seen, and nothing is redrawn while you work.

use image::RgbaImage;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

/// A position in the frame's pixels.
pub type Point = (f32, f32);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Brush,
    Highlighter,
    Line,
    Arrow,
    Rectangle,
    Fill,
    Ellipse,
    Number,
    Pixelate,
}

impl Tool {
    /// In toolbar order.
    pub const ALL: [Tool; 9] = [
        Self::Brush,
        Self::Highlighter,
        Self::Line,
        Self::Arrow,
        Self::Rectangle,
        Self::Fill,
        Self::Ellipse,
        Self::Number,
        Self::Pixelate,
    ];

    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "b" => Self::Brush,
            "h" => Self::Highlighter,
            "l" => Self::Line,
            "a" => Self::Arrow,
            "r" => Self::Rectangle,
            "f" => Self::Fill,
            "o" => Self::Ellipse,
            "n" => Self::Number,
            "x" => Self::Pixelate,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Brush => "brush",
            Self::Highlighter => "marker",
            Self::Line => "line",
            Self::Arrow => "arrow",
            Self::Rectangle => "rect",
            Self::Fill => "box",
            Self::Ellipse => "oval",
            Self::Number => "number",
            Self::Pixelate => "pixelate",
        }
    }

    /// Freehand tools keep the whole path; the others only its two ends.
    pub fn freehand(self) -> bool {
        matches!(self, Self::Brush | Self::Highlighter)
    }
}

/// A mark being drawn.
pub struct Draft {
    pub tool: Tool,
    /// RGB.
    pub color: u32,
    /// Stroke width in frame pixels; the other sizes follow from it.
    pub width: f32,
    /// What a Number mark says.
    pub number: u32,
    pub points: Vec<Point>,
}

/// A rasterized mark: straight-alpha BGRA, placed at (x, y) in the frame.
pub struct Bitmap {
    pub x: u32,
    pub y: u32,
    pub image: RgbaImage,
}

impl Draft {
    /// Follows the pointer. `snap` (Shift) gives 45 degree lines and squares.
    pub fn drag(&mut self, to: Point, snap: bool) {
        if self.tool.freehand() {
            let Some(&last) = self.points.last() else {
                return;
            };
            // tiny steps add points but no detail
            if (to.0 - last.0).hypot(to.1 - last.1) < 2. {
                return;
            }
            let n = self.points.len();
            if n >= 2 && straight(self.points[n - 2], last, to) {
                self.points[n - 1] = to;
            } else {
                self.points.push(to);
            }
        } else if self.tool == Tool::Number {
            self.points = vec![to];
        } else {
            let start = self.points[0];
            let end = match self.tool {
                Tool::Line | Tool::Arrow if snap => snap_angle(start, to),
                _ if snap => snap_square(start, to),
                _ => to,
            };
            self.points.truncate(1);
            self.points.push(end);
        }
    }

    fn head(&self) -> f32 {
        (self.width * 4.).max(12.)
    }

    fn radius(&self) -> f32 {
        self.width * 3.5
    }

    /// Draws the mark. `base` is the frozen frame (BGRA) and `under` the marks
    /// already on it, as `export` takes them; Pixelate reads both.
    /// None for a mark too small to show.
    pub fn rasterize<'a>(
        &self,
        base: &[u8],
        frame: (u32, u32),
        under: impl Iterator<Item = (u32, u32, &'a [u8], u32)>,
    ) -> Option<Bitmap> {
        let first = *self.points.first()?;
        let last = *self.points.last()?;
        // a single click is a dot or a number, but not a line or a box
        let click_is_enough = self.tool.freehand() || self.tool == Tool::Number;
        if !click_is_enough && (last.0 - first.0).hypot(last.1 - first.1) < 3. {
            return None;
        }

        let pad = match self.tool {
            Tool::Number => self.radius() + 2.,
            Tool::Arrow => self.head() + self.width,
            Tool::Pixelate | Tool::Fill => 0.,
            _ => self.width / 2. + 2.,
        };
        let (mut x0, mut y0, mut x1, mut y1) = (first.0, first.1, first.0, first.1);
        for &(x, y) in &self.points {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let x = (x0 - pad).floor().max(0.) as u32;
        let y = (y0 - pad).floor().max(0.) as u32;
        let right = ((x1 + pad).ceil().max(0.) as u32).min(frame.0);
        let bottom = ((y1 + pad).ceil().max(0.) as u32).min(frame.1);
        let (w, h) = (right.checked_sub(x)?, bottom.checked_sub(y)?);
        if w == 0 || h == 0 {
            return None;
        }

        if self.tool == Tool::Pixelate {
            let block = (self.width * 3.).max(8.) as u32;
            // blur what is visible, not the bare frame beneath the earlier marks
            let seen = export(base, frame.0, (x, y, w, h), under)?;
            let mut image = pixelate(seen.as_raw(), w, (0, 0, w, h), block)?;
            // export gives RGBA, marks are BGRA
            image.pixels_mut().for_each(|p| p.0.swap(0, 2));
            return Some(Bitmap { x, y, image });
        }

        let mut map = Pixmap::new(w, h)?;
        let alpha = if self.tool == Tool::Highlighter {
            0x73
        } else {
            0xff
        };
        let paint = paint(self.color, alpha);
        let stroke = Stroke {
            width: self.width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let shift = Transform::from_translate(-(x as f32), -(y as f32));
        let line = |map: &mut Pixmap, path: Option<Path>| {
            if let Some(path) = path {
                map.stroke_path(&path, &paint, &stroke, shift, None);
            }
        };
        let fill = |map: &mut Pixmap, path: Option<Path>| {
            if let Some(path) = path {
                map.fill_path(&path, &paint, FillRule::Winding, shift, None);
            }
        };
        let area = Rect::from_ltrb(
            first.0.min(last.0),
            first.1.min(last.1),
            first.0.max(last.0),
            first.1.max(last.1),
        );

        match self.tool {
            Tool::Brush | Tool::Highlighter if self.points.len() == 1 => {
                fill(
                    &mut map,
                    PathBuilder::from_circle(first.0, first.1, self.width / 2.),
                );
            }
            Tool::Brush | Tool::Highlighter => line(&mut map, polyline(&self.points)),
            Tool::Line => line(&mut map, polyline(&[first, last])),
            Tool::Arrow => {
                let angle = (last.1 - first.1).atan2(last.0 - first.0);
                let wing = |side: f32| {
                    let a = angle + std::f32::consts::PI + side;
                    (
                        last.0 + self.head() * a.cos(),
                        last.1 + self.head() * a.sin(),
                    )
                };
                line(&mut map, polyline(&[first, last]));
                line(&mut map, polyline(&[wing(-0.5), last, wing(0.5)]));
            }
            Tool::Rectangle => line(&mut map, area.map(PathBuilder::from_rect)),
            Tool::Fill => fill(&mut map, area.map(PathBuilder::from_rect)),
            Tool::Ellipse => line(&mut map, area.and_then(PathBuilder::from_oval)),
            Tool::Number => {
                let r = self.radius();
                fill(&mut map, PathBuilder::from_circle(last.0, last.1, r));
                digits(
                    &mut map,
                    self.number,
                    (last.0 - x as f32, last.1 - y as f32),
                    r,
                    self.color,
                );
            }
            Tool::Pixelate => {}
        }

        // tiny-skia gives premultiplied RGBA, GPUI wants straight BGRA
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        for pixel in map.pixels() {
            let c = pixel.demultiply();
            out.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
        }
        Some(Bitmap {
            x,
            y,
            image: RgbaImage::from_raw(w, h, out)?,
        })
    }
}

fn paint(rgb: u32, alpha: u8) -> Paint<'static> {
    let [_, r, g, b] = rgb.to_be_bytes();
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, alpha);
    paint.anti_alias = true;
    paint
}

fn polyline(points: &[Point]) -> Option<Path> {
    let (first, rest) = points.split_first()?;
    let mut path = PathBuilder::new();
    path.move_to(first.0, first.1);
    for p in rest {
        path.line_to(p.0, p.1);
    }
    path.finish()
}

/// A 3x5 digit font, one bit per cell, so numbering needs no font library.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

fn digits(map: &mut Pixmap, number: u32, (cx, cy): Point, radius: f32, circle: u32) {
    let text = number.to_string();
    let cell = radius / if text.len() > 1 { 5. } else { 4. };
    let [_, r, g, b] = circle.to_be_bytes();
    // dark digits on a light circle, white on a dark one
    let light = 3 * u32::from(r) + 6 * u32::from(g) + u32::from(b) > 1400;
    let ink = paint(if light { 0x000000 } else { 0xffffff }, 255);
    let width = (text.len() * 4 - 1) as f32 * cell;
    for (n, digit) in text.bytes().map(|d| usize::from(d - b'0')).enumerate() {
        for (row, bits) in DIGITS[digit].iter().enumerate() {
            for col in 0..3 {
                if bits & (4 >> col) == 0 {
                    continue;
                }
                let x = cx - width / 2. + (n * 4 + col) as f32 * cell;
                let y = cy - 2.5 * cell + row as f32 * cell;
                if let Some(rect) = Rect::from_xywh(x, y, cell, cell) {
                    map.fill_rect(rect, &ink, Transform::identity(), None);
                }
            }
        }
    }
}

/// Replaces each block of the area with its average color.
fn pixelate(
    base: &[u8],
    base_width: u32,
    (x, y, w, h): (u32, u32, u32, u32),
    block: u32,
) -> Option<RgbaImage> {
    let mut out = RgbaImage::new(w, h);
    for by in (0..h).step_by(block as usize) {
        for bx in (0..w).step_by(block as usize) {
            let (bw, bh) = (block.min(w - bx), block.min(h - by));
            let mut sum = [0u64; 3];
            for row in y + by..y + by + bh {
                let start = (row as usize * base_width as usize + (x + bx) as usize) * 4;
                for p in base.get(start..start + bw as usize * 4)?.chunks_exact(4) {
                    for c in 0..3 {
                        sum[c] += u64::from(p[c]);
                    }
                }
            }
            let n = u64::from(bw) * u64::from(bh);
            let avg = image::Rgba([
                (sum[0] / n) as u8,
                (sum[1] / n) as u8,
                (sum[2] / n) as u8,
                255,
            ]);
            for py in by..by + bh {
                for px in bx..bx + bw {
                    out.put_pixel(px, py, avg);
                }
            }
        }
    }
    Some(out)
}

/// Cuts `area` out of the BGRA frame, blends the marks over it and returns RGBA.
pub fn export<'a>(
    base: &[u8],
    base_width: u32,
    (x, y, w, h): (u32, u32, u32, u32),
    marks: impl Iterator<Item = (u32, u32, &'a [u8], u32)>,
) -> Option<RgbaImage> {
    let row = w as usize * 4;
    let mut out = Vec::with_capacity(row * h as usize);
    for line in y..y + h {
        let start = (line as usize * base_width as usize + x as usize) * 4;
        out.extend_from_slice(base.get(start..start + row)?);
    }

    // marks are (left, top, BGRA pixels, width), oldest first
    for (mx, my, pixels, mw) in marks {
        for (dy, line) in pixels.chunks_exact(mw as usize * 4).enumerate() {
            let fy = my + dy as u32;
            if fy < y || fy >= y + h {
                continue;
            }
            for (dx, src) in line.chunks_exact(4).enumerate() {
                let fx = mx + dx as u32;
                if src[3] == 0 || fx < x || fx >= x + w {
                    continue;
                }
                let at = ((fy - y) as usize * w as usize + (fx - x) as usize) * 4;
                let a = u32::from(src[3]);
                for c in 0..3 {
                    let below = u32::from(out[at + c]);
                    out[at + c] = ((u32::from(src[c]) * a + below * (255 - a) + 127) / 255) as u8;
                }
            }
        }
    }

    out.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    RgbaImage::from_raw(w, h, out)
}

/// True when `middle` lies on the way from `a` to `b`, so it can be dropped.
fn straight(a: Point, middle: Point, b: Point) -> bool {
    let (sx, sy) = (b.0 - a.0, b.1 - a.1);
    let length = sx.hypot(sy);
    let forward = (middle.0 - a.0) * (b.0 - middle.0) + (middle.1 - a.1) * (b.1 - middle.1) >= 0.;
    length > 0. && forward && (sx * (a.1 - middle.1) - (a.0 - middle.0) * sy).abs() / length <= 0.75
}

fn snap_angle(start: Point, end: Point) -> Point {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let step = std::f32::consts::FRAC_PI_4;
    let angle = (dy.atan2(dx) / step).round() * step;
    let length = dx.hypot(dy);
    (
        start.0 + angle.cos() * length,
        start.1 + angle.sin() * length,
    )
}

fn snap_square(start: Point, end: Point) -> Point {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let side = dx.abs().max(dy.abs());
    (start.0 + side.copysign(dx), start.1 + side.copysign(dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps() {
        assert_eq!(snap_square((0., 0.), (10., -4.)), (10., -10.));
        let (x, y) = snap_angle((0., 0.), (100., 3.));
        assert!(x > 99. && y.abs() < 0.01);
    }

    #[test]
    fn pixelate_reads_the_marks_below() {
        // a blue frame fully covered by a red box
        let base = [255, 0, 0, 255].repeat(16);
        let red = [0, 0, 255, 255].repeat(16);
        let draft = Draft {
            tool: Tool::Pixelate,
            color: 0,
            width: 1.,
            number: 1,
            points: vec![(0., 0.), (4., 4.)],
        };
        let under = [(0, 0, &red[..], 4)].into_iter();
        let out = draft.rasterize(&base, (4, 4), under).unwrap();
        assert_eq!(out.image.into_raw(), red);
    }

    #[test]
    fn export_blends_marks_and_swaps_to_rgba() {
        // one blue pixel, with a half transparent red mark over it
        let base = [255, 0, 0, 255];
        let mark: [u8; 4] = [0, 0, 255, 128];
        let out = export(&base, 1, (0, 0, 1, 1), [(0, 0, &mark[..], 1)].into_iter()).unwrap();
        assert_eq!(out.into_raw(), [128, 0, 127, 255]);
    }
}

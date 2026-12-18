//! OpenWork Atelier: a small native Rust GUI showcase for OpenWork.
//!
//! The window comes from `minifb`; every pixel, rounded card, brush dab,
//! bitmap glyph and the PNG screenshot writer are plain Rust.

use minifb::{Key, KeyRepeat, MouseButton, MouseMode, Window, WindowOptions};
use std::io;
use std::path::Path;

const WIDTH: usize = 760;
const HEIGHT: usize = 520;

const PAPER: u32 = 0xFBF7F2;
const CARD: u32 = 0xFFFDF9;
const CLAY: u32 = 0xB4553A;
const HONEY: u32 = 0xD3913C;
const HONEY_LIGHT: u32 = 0xF2C078;
const HONEY_SOFT: u32 = 0xF8E8CC;
const OLIVE: u32 = 0x5B7A52;
const OLIVE_SOFT: u32 = 0x7C9A72;
const INK: u32 = 0x241C16;
const MUTED: u32 = 0x7B6A5D;
const LINE: u32 = 0xE7DCCF;
const CANVAS_BG: u32 = 0xFFF8EE;

const PALETTE: [u32; 4] = [CLAY, HONEY, OLIVE, INK];
const COLOR_NAMES: [&str; 4] = ["CLAY", "HONEY", "OLIVE", "INK"];

const CANVAS: Rect = Rect {
    x: 44,
    y: 112,
    w: 452,
    h: 368,
};
const CLEAR_BUTTON: Rect = Rect {
    x: 524,
    y: 394,
    w: 204,
    h: 42,
};
const SPRINKLE_BUTTON: Rect = Rect {
    x: 524,
    y: 448,
    w: 204,
    h: 42,
};
const SWATCH_X: [i32; 4] = [556, 602, 648, 694];
const SWATCH_Y: i32 = 172;
const SWATCH_RADIUS: i32 = 17;
const MAX_MARKS: usize = 12_000;

const USAGE: &str = "usage: openwork-rust-gui [--screenshot <file.png>] [--help]";

#[derive(Clone, Copy)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Rect {
    fn contains(&self, x: usize, y: usize) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    #[cfg(test)]
    fn center(&self) -> (usize, usize) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

#[derive(Clone, Copy)]
struct Dab {
    x: i32,
    y: i32,
    r: i32,
    color: u32,
}

struct App {
    color: usize,
    dabs: u32,
    marks: Vec<Dab>,
    show_starter: bool,
    last_mark: Option<(i32, i32)>,
    mouse: Option<(usize, usize)>,
}

impl App {
    fn new() -> Self {
        Self {
            color: 0,
            dabs: 0,
            marks: Vec::new(),
            show_starter: true,
            last_mark: None,
            mouse: None,
        }
    }

    fn add_dab(&mut self, x: i32, y: i32, r: i32, color: u32) {
        let dab = Dab { x, y, r, color };
        if self.marks.len() >= MAX_MARKS {
            let slot = (self.dabs as usize) % MAX_MARKS;
            self.marks[slot] = dab;
        } else {
            self.marks.push(dab);
        }
        self.dabs = self.dabs.saturating_add(1);
    }

    fn clear(&mut self) {
        self.marks.clear();
        self.dabs = 0;
        self.show_starter = false;
        self.last_mark = None;
    }

    fn sprinkle(&mut self) {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64
            ^ (self.dabs as u64).wrapping_mul(0x2545_F491_4F6C_DD1D)
            ^ (self.marks.len() as u64);
        for _ in 0..26 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let rx = (seed >> 33) % (CANVAS.w as u64 - 40);
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let ry = (seed >> 33) % (CANVAS.h as u64 - 40);
            let r = 3 + ((seed >> 17) % 6) as i32;
            let color = PALETTE[((seed >> 40) % 4) as usize];
            let x = CANVAS.x as i32 + 20 + rx as i32;
            let y = CANVAS.y as i32 + 20 + ry as i32;
            self.add_dab(x, y, r, color);
        }
    }

    fn swatch_at(&self, x: usize, y: usize) -> Option<usize> {
        for (index, sx) in SWATCH_X.iter().enumerate() {
            let dx = x as i32 - *sx;
            let dy = y as i32 - SWATCH_Y;
            let limit = SWATCH_RADIUS + 5;
            if dx * dx + dy * dy <= limit * limit {
                return Some(index);
            }
        }
        None
    }

    fn update_mouse(&mut self, mouse: Option<(usize, usize)>, down: bool, was_down: bool) {
        self.mouse = mouse;
        let pressed = down && !was_down;
        if let Some((mx, my)) = mouse {
            if pressed {
                if CLEAR_BUTTON.contains(mx, my) {
                    self.clear();
                } else if SPRINKLE_BUTTON.contains(mx, my) {
                    self.sprinkle();
                } else if let Some(index) = self.swatch_at(mx, my) {
                    self.color = index;
                }
            }
            if down && CANVAS.contains(mx, my) {
                let x = (mx as i32).clamp(CANVAS.x as i32 + 4, (CANVAS.x + CANVAS.w) as i32 - 5);
                let y = (my as i32).clamp(CANVAS.y as i32 + 4, (CANVAS.y + CANVAS.h) as i32 - 5);
                let far_enough = match self.last_mark {
                    None => true,
                    Some((lx, ly)) => {
                        let dx = x - lx;
                        let dy = y - ly;
                        dx * dx + dy * dy >= 36
                    }
                };
                if far_enough {
                    let color = PALETTE[self.color];
                    self.add_dab(x, y, 9, color);
                    self.last_mark = Some((x, y));
                }
            }
        }
        if !down {
            self.last_mark = None;
        }
    }

    fn update_key(&mut self, key: Key) {
        match key {
            Key::Key1 => self.color = 0,
            Key::Key2 => self.color = 1,
            Key::Key3 => self.color = 2,
            Key::Key4 => self.color = 3,
            Key::C => self.clear(),
            Key::S => self.sprinkle(),
            _ => {}
        }
    }
}

struct Painter<'a> {
    pixels: &'a mut [u32],
    width: i32,
    height: i32,
    clip: (i32, i32, i32, i32),
}

impl<'a> Painter<'a> {
    fn new(pixels: &'a mut [u32], width: usize, height: usize) -> Self {
        Self {
            pixels,
            width: width as i32,
            height: height as i32,
            clip: (0, 0, width as i32, height as i32),
        }
    }

    fn set_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.clip = (x, y, x + w, y + h);
    }

    fn reset_clip(&mut self) {
        self.clip = (0, 0, self.width, self.height);
    }

    fn set_pixel(&mut self, x: i32, y: i32, color: u32) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        if x < cx0 || y < cy0 || x >= cx1 || y >= cy1 {
            return;
        }
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        self.pixels[(y * self.width + x) as usize] = color;
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        for py in y..y + h {
            for px in x..x + w {
                self.set_pixel(px, py, color);
            }
        }
    }

    fn fill_rounded_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: f32, color: u32) {
        let (x0, y0, x1, y1) = (
            x.max(0),
            y.max(0),
            (x + w).min(self.width),
            (y + h).min(self.height),
        );
        for py in y0..y1 {
            for px in x0..x1 {
                if inside_rounded(
                    px as f32 + 0.5,
                    py as f32 + 0.5,
                    x as f32,
                    y as f32,
                    w as f32,
                    h as f32,
                    r,
                ) {
                    self.set_pixel(px, py, color);
                }
            }
        }
    }

    fn rounded_outline(
        &mut self,
        bounds: (i32, i32, i32, i32),
        r: f32,
        thickness: f32,
        color: u32,
    ) {
        let (x, y, w, h) = bounds;
        let (x0, y0, x1, y1) = (
            x.max(0),
            y.max(0),
            (x + w).min(self.width),
            (y + h).min(self.height),
        );
        for py in y0..y1 {
            for px in x0..x1 {
                let fx = px as f32 + 0.5;
                let fy = py as f32 + 0.5;
                let outer = inside_rounded(fx, fy, x as f32, y as f32, w as f32, h as f32, r);
                let inner = inside_rounded(
                    fx,
                    fy,
                    x as f32 + thickness,
                    y as f32 + thickness,
                    w as f32 - 2.0 * thickness,
                    h as f32 - 2.0 * thickness,
                    (r - thickness).max(0.0),
                );
                if outer && !inner {
                    self.set_pixel(px, py, color);
                }
            }
        }
    }

    fn fill_circle(&mut self, cx: i32, cy: i32, r: i32, color: u32) {
        if r <= 0 {
            return;
        }
        let r2 = (r as f32) * (r as f32);
        let (x0, y0) = ((cx - r).max(0), (cy - r).max(0));
        let (x1, y1) = ((cx + r + 1).min(self.width), (cy + r + 1).min(self.height));
        for py in y0..y1 {
            for px in x0..x1 {
                let dx = px as f32 + 0.5 - cx as f32;
                let dy = py as f32 + 0.5 - cy as f32;
                if dx * dx + dy * dy <= r2 {
                    self.set_pixel(px, py, color);
                }
            }
        }
    }

    fn ring(&mut self, cx: i32, cy: i32, r: i32, thickness: i32, color: u32) {
        let outer = (r as f32) * (r as f32);
        let inner = ((r - thickness).max(0) as f32) * ((r - thickness).max(0) as f32);
        let reach = r.max(1);
        let (x0, y0) = ((cx - reach).max(0), (cy - reach).max(0));
        let (x1, y1) = (
            (cx + reach + 1).min(self.width),
            (cy + reach + 1).min(self.height),
        );
        for py in y0..y1 {
            for px in x0..x1 {
                let dx = px as f32 + 0.5 - cx as f32;
                let dy = py as f32 + 0.5 - cy as f32;
                let d2 = dx * dx + dy * dy;
                if d2 <= outer && d2 > inner {
                    self.set_pixel(px, py, color);
                }
            }
        }
    }

    fn thick_segment(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32, color: u32) {
        let r2 = radius * radius;
        let min_x = (x0.min(x1) - radius).floor() as i32;
        let max_x = (x0.max(x1) + radius).ceil() as i32;
        let min_y = (y0.min(y1) - radius).floor() as i32;
        let max_y = (y0.max(y1) + radius).ceil() as i32;
        let vx = x1 - x0;
        let vy = y1 - y0;
        let len2 = vx * vx + vy * vy;
        for py in min_y.max(0)..max_y.min(self.height) {
            for px in min_x.max(0)..max_x.min(self.width) {
                let qx = px as f32 + 0.5;
                let qy = py as f32 + 0.5;
                let t = if len2 <= f32::EPSILON {
                    0.0
                } else {
                    (((qx - x0) * vx + (qy - y0) * vy) / len2).clamp(0.0, 1.0)
                };
                let dx = qx - (x0 + t * vx);
                let dy = qy - (y0 + t * vy);
                if dx * dx + dy * dy <= r2 {
                    self.set_pixel(px, py, color);
                }
            }
        }
    }

    fn text(&mut self, text: &str, x: i32, y: i32, scale: i32, color: u32) {
        let mut cursor = x;
        for character in text.chars() {
            let rows = glyph(character);
            for (row, bits) in rows.iter().enumerate() {
                for column in 0..5 {
                    if bits & (0b10000 >> column) != 0 {
                        self.fill_rect(
                            cursor + column * scale,
                            y + row as i32 * scale,
                            scale,
                            scale,
                            color,
                        );
                    }
                }
            }
            cursor += 6 * scale;
        }
    }
}

fn inside_rounded(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    if w <= 0.0 || h <= 0.0 || px < x || py < y || px >= x + w || py >= y + h {
        return false;
    }
    let r = r.min(w / 2.0).min(h / 2.0);
    if r <= 0.0 {
        return true;
    }
    let ix = px.clamp(x + r, x + w - r);
    let iy = py.clamp(y + r, y + h - r);
    let dx = px - ix;
    let dy = py - iy;
    dx * dx + dy * dy <= r * r
}

fn text_width(text: &str, scale: i32) -> i32 {
    let count = text.chars().count() as i32;
    if count == 0 {
        0
    } else {
        count * 6 * scale - scale
    }
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let blend = |shift: u32| {
        let ca = ((a >> shift) & 0xFF) as f32;
        let cb = ((b >> shift) & 0xFF) as f32;
        ((ca + (cb - ca) * t).round() as u32) << shift
    };
    blend(16) | blend(8) | blend(0)
}

/// A compact 5x7 uppercase bitmap font.
fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b01110, 0b00000, 0b00000, 0b00000,
        ],
        '.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100,
        ],
        ':' => [
            0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000,
        ],
        '!' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100,
        ],
        '/' => [
            0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
        ],
        '+' => [
            0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
        ],
        '&' => [
            0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101,
        ],
        '?' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100,
        ],
        _ => [0b00000; 7],
    }
}

fn draw_starter(p: &mut Painter<'_>) {
    // Honey sun with a soft halo.
    p.fill_circle(408, 205, 76, HONEY_SOFT);
    p.fill_circle(408, 205, 50, HONEY);
    p.fill_circle(390, 188, 14, HONEY_LIGHT);
    // Olive hills.
    p.fill_circle(90, 548, 196, OLIVE);
    p.fill_circle(340, 570, 170, OLIVE_SOFT);
    // Ink birds.
    for (bx, by) in [(120, 190), (156, 166), (198, 200)] {
        p.thick_segment(
            (bx - 10) as f32,
            by as f32,
            bx as f32,
            (by - 6) as f32,
            2.5,
            INK,
        );
        p.thick_segment(
            bx as f32,
            (by - 6) as f32,
            (bx + 10) as f32,
            by as f32,
            2.5,
            INK,
        );
    }
    // A clay ribbon across the hills.
    let mut previous: Option<(f32, f32)> = None;
    let mut x = 72.0f32;
    while x <= 470.0 {
        let t = (x - 72.0) / 398.0;
        let y = 318.0
            + (t * std::f32::consts::TAU * 1.25).sin() * 44.0
            + (t * std::f32::consts::TAU * 3.0).sin() * 9.0;
        if let Some((px, py)) = previous {
            p.thick_segment(px, py, x, y, 7.5, CLAY);
        }
        previous = Some((x, y));
        x += 6.0;
    }
    // Honey dots.
    for (dx, dy, r) in [(118, 262, 6), (154, 244, 4), (424, 300, 6), (446, 322, 4)] {
        p.fill_circle(dx, dy, r, HONEY);
    }
}

fn draw_button(
    p: &mut Painter<'_>,
    rect: Rect,
    label: &str,
    fill: u32,
    text_color: u32,
    hover: bool,
) {
    let color = if hover { mix(fill, PAPER, 0.18) } else { fill };
    p.fill_rounded_rect(
        rect.x as i32,
        rect.y as i32,
        rect.w as i32,
        rect.h as i32,
        12.0,
        color,
    );
    let scale = 2;
    let width = text_width(label, scale);
    let tx = rect.x as i32 + (rect.w as i32 - width) / 2;
    let ty = rect.y as i32 + (rect.h as i32 - 7 * scale) / 2;
    p.text(label, tx, ty, scale, text_color);
}

fn render(app: &App, buffer: &mut [u32]) {
    buffer.fill(PAPER);
    let mut p = Painter::new(buffer, WIDTH, HEIGHT);

    // Header.
    p.fill_rounded_rect(36, 30, 44, 44, 14.0, CLAY);
    p.fill_circle(58, 52, 10, HONEY_LIGHT);
    p.text("OPENWORK ATELIER", 92, 32, 3, INK);
    p.text("NATIVE RUST GUI SHOWCASE FROM OW", 92, 68, 2, MUTED);
    p.fill_rounded_rect(612, 36, 112, 28, 14.0, HONEY_SOFT);
    p.text("RUST MINIFB", 635, 46, 1, CLAY);

    // Canvas card.
    p.fill_rounded_rect(32, 100, 476, 392, 18.0, CARD);
    p.rounded_outline((32, 100, 476, 392), 18.0, 1.5, LINE);
    p.fill_rect(
        CANVAS.x as i32,
        CANVAS.y as i32,
        CANVAS.w as i32,
        CANVAS.h as i32,
        CANVAS_BG,
    );
    p.set_clip(
        CANVAS.x as i32,
        CANVAS.y as i32,
        CANVAS.w as i32,
        CANVAS.h as i32,
    );
    if app.show_starter {
        draw_starter(&mut p);
    }
    for dab in &app.marks {
        p.fill_circle(dab.x, dab.y, dab.r, dab.color);
    }
    p.reset_clip();

    // Color card.
    p.fill_rounded_rect(524, 100, 204, 150, 16.0, CARD);
    p.rounded_outline((524, 100, 204, 150), 16.0, 1.5, LINE);
    p.text("COLOR", 540, 118, 2, MUTED);
    for (index, sx) in SWATCH_X.iter().enumerate() {
        if index == app.color {
            p.ring(*sx, SWATCH_Y, SWATCH_RADIUS + 6, 3, INK);
        } else {
            p.ring(*sx, SWATCH_Y, SWATCH_RADIUS + 4, 1, LINE);
        }
        p.fill_circle(*sx, SWATCH_Y, SWATCH_RADIUS, PALETTE[index]);
    }
    p.text(COLOR_NAMES[app.color], 540, 212, 2, INK);
    p.text("KEYS 1-4", 654, 218, 1, MUTED);

    // Counter card.
    p.fill_rounded_rect(524, 262, 204, 118, 16.0, CARD);
    p.rounded_outline((524, 262, 204, 118), 16.0, 1.5, LINE);
    p.text("DABS", 540, 276, 2, MUTED);
    let count = app.dabs.to_string();
    p.text(&count, 540, 302, 4, CLAY);
    p.text("ON THE CANVAS", 540, 350, 1, MUTED);

    // Buttons.
    let clear_hover = app
        .mouse
        .map(|(x, y)| CLEAR_BUTTON.contains(x, y))
        .unwrap_or(false);
    let sprinkle_hover = app
        .mouse
        .map(|(x, y)| SPRINKLE_BUTTON.contains(x, y))
        .unwrap_or(false);
    draw_button(&mut p, CLEAR_BUTTON, "CLEAR", CLAY, CARD, clear_hover);
    draw_button(
        &mut p,
        SPRINKLE_BUTTON,
        "SPRINKLE",
        HONEY,
        INK,
        sprinkle_hover,
    );

    // Footer.
    p.text(
        "DRAG TO PAINT   1-4 COLORS   C CLEAR   S SPRINKLE   ESC QUIT",
        36,
        502,
        1,
        MUTED,
    );
}

fn write_png(path: &Path, width: usize, height: usize, pixels: &[u32]) -> io::Result<()> {
    let mut raw = Vec::with_capacity(height * (1 + width * 3));
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            let color = pixels[y * width + x];
            raw.push(((color >> 16) & 0xFF) as u8);
            raw.push(((color >> 8) & 0xFF) as u8);
            raw.push((color & 0xFF) as u8);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (index, chunk) in chunks.iter().enumerate() {
        zlib.push(if index + 1 == chunks.len() { 1 } else { 0 });
        let length = chunk.len() as u16;
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut header = Vec::new();
    header.extend_from_slice(&(width as u32).to_be_bytes());
    header.extend_from_slice(&(height as u32).to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    write_chunk(&mut png, b"IHDR", &header);
    write_chunk(&mut png, b"IDAT", &zlib);
    write_chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png)
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn main() {
    let mut screenshot: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return;
            }
            "--screenshot" => match args.next() {
                Some(path) => screenshot = Some(path),
                None => {
                    eprintln!("ow: --screenshot needs a file path");
                    std::process::exit(2);
                }
            },
            other => {
                eprintln!("ow: unknown argument `{other}`\n{USAGE}");
                std::process::exit(2);
            }
        }
    }

    let mut window = match Window::new(
        "OpenWork Atelier",
        WIDTH,
        HEIGHT,
        WindowOptions {
            resize: false,
            ..WindowOptions::default()
        },
    ) {
        Ok(window) => window,
        Err(error) => {
            eprintln!(
                "ow: no display is available for this Rust GUI app. Set DISPLAY (X11 or XWayland) and run it on a desktop, or use xvfb-run on a headless machine.\n{error}"
            );
            std::process::exit(1);
        }
    };
    window.set_target_fps(30);

    let mut app = App::new();
    let mut buffer = vec![PAPER; WIDTH * HEIGHT];
    let mut was_down = false;
    let mut frames = 0usize;
    while window.is_open() && !window.is_key_down(Key::Escape) && !window.is_key_down(Key::Q) {
        let mouse = window
            .get_mouse_pos(MouseMode::Clamp)
            .map(|(x, y)| (x as usize, y as usize));
        let down = window.get_mouse_down(MouseButton::Left);
        app.update_mouse(mouse, down, was_down);
        was_down = down;
        for key in window.get_keys_pressed(KeyRepeat::No) {
            app.update_key(key);
        }
        render(&app, &mut buffer);
        if let Err(error) = window.update_with_buffer(&buffer, WIDTH, HEIGHT) {
            eprintln!("ow: could not draw the window: {error}");
            std::process::exit(1);
        }
        frames += 1;
        if let Some(path) = &screenshot {
            if frames >= 4 {
                if let Err(error) = write_png(Path::new(path), WIDTH, HEIGHT, &buffer) {
                    eprintln!("ow: could not write screenshot {path}: {error}");
                    std::process::exit(1);
                }
                println!("saved screenshot: {path} ({WIDTH}x{HEIGHT})");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(app: &mut App, x: usize, y: usize) {
        app.update_mouse(Some((x, y)), true, false);
        app.update_mouse(Some((x, y)), false, true);
    }

    #[test]
    fn palette_matches_openwork_colors() {
        assert_eq!(PAPER, 0xFBF7F2);
        assert_eq!(CLAY, 0xB4553A);
        assert_eq!(HONEY, 0xD3913C);
        assert_eq!(OLIVE, 0x5B7A52);
        assert_eq!(INK, 0x241C16);
        assert_eq!(PALETTE, [CLAY, HONEY, OLIVE, INK]);
    }

    #[test]
    fn clicking_the_canvas_paints_a_dab() {
        let mut app = App::new();
        click(&mut app, 180, 220);
        assert_eq!(app.dabs, 1);
        assert_eq!(app.marks.len(), 1);
        assert_eq!(app.marks[0].color, CLAY);
    }

    #[test]
    fn dragging_paints_several_dabs_but_a_still_click_does_not() {
        let mut app = App::new();
        app.update_mouse(Some((100, 200)), true, false);
        app.update_mouse(Some((102, 201)), true, true);
        assert_eq!(app.dabs, 1);
        app.update_mouse(Some((160, 220)), true, true);
        assert_eq!(app.dabs, 2);
        app.update_mouse(Some((160, 220)), false, true);
    }

    #[test]
    fn swatch_click_selects_a_color() {
        let mut app = App::new();
        click(&mut app, SWATCH_X[1] as usize, SWATCH_Y as usize);
        assert_eq!(app.color, 1);
        click(&mut app, SWATCH_X[3] as usize, SWATCH_Y as usize);
        assert_eq!(app.color, 3);
        click(&mut app, 150, 200);
        assert_eq!(app.marks[0].color, INK);
    }

    #[test]
    fn clear_and_sprinkle_buttons_change_the_state() {
        let mut app = App::new();
        click(&mut app, 180, 220);
        let (cx, cy) = CLEAR_BUTTON.center();
        click(&mut app, cx, cy);
        assert_eq!(app.dabs, 0);
        assert!(app.marks.is_empty());
        assert!(!app.show_starter);

        let (sx, sy) = SPRINKLE_BUTTON.center();
        click(&mut app, sx, sy);
        assert_eq!(app.dabs, 26);
        assert_eq!(app.marks.len(), 26);
        let mut colors: Vec<u32> = app.marks.iter().map(|dab| dab.color).collect();
        colors.sort_unstable();
        colors.dedup();
        assert!(colors.len() >= 3, "sprinkle uses several palette colors");
        for dab in &app.marks {
            assert!(dab.x > CANVAS.x as i32 && dab.x < (CANVAS.x + CANVAS.w) as i32);
            assert!(dab.y > CANVAS.y as i32 && dab.y < (CANVAS.y + CANVAS.h) as i32);
        }
    }

    #[test]
    fn keyboard_shortcuts_work() {
        let mut app = App::new();
        app.update_key(Key::Key3);
        assert_eq!(app.color, 2);
        app.update_key(Key::S);
        assert!(app.dabs > 0);
        app.update_key(Key::C);
        assert_eq!(app.dabs, 0);
        assert!(app.marks.is_empty());
    }

    #[test]
    fn render_draws_paper_and_palette_pixels() {
        let mut app = App::new();
        let mut buffer = vec![0u32; WIDTH * HEIGHT];
        render(&app, &mut buffer);
        assert_eq!(buffer[0], PAPER);
        assert!(buffer.contains(&HONEY));
        assert!(buffer.contains(&OLIVE));
        assert!(buffer.contains(&CLAY));
        assert!(buffer.contains(&INK));
        app.update_key(Key::Key2);
        click(&mut app, 200, 250);
        let before = buffer.clone();
        render(&app, &mut buffer);
        assert_ne!(before, buffer, "painting changes the next frame");
    }

    #[test]
    fn screenshot_writer_makes_a_real_png() {
        let mut pixels = vec![PAPER; 8 * 6];
        pixels[0] = CLAY;
        let path =
            std::env::temp_dir().join(format!("openwork-atelier-{}.png", std::process::id()));
        write_png(&path, 8, 6, &pixels).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(&bytes[12..16], b"IHDR");
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        assert_eq!((width, height), (8, 6));
        assert!(bytes.windows(4).any(|window| window == b"IEND"));
        assert!(bytes.len() > 60);
        // The stored zlib stream holds one filter byte and three bytes per pixel.
        let start = bytes.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        assert_eq!(bytes[start], 0x78);
        assert_eq!(bytes[start + 1], 0x01);
        assert_eq!(bytes[start + 2], 0x01);
        let len = u16::from_le_bytes([bytes[start + 3], bytes[start + 4]]) as usize;
        assert_eq!(len, 6 * (1 + 8 * 3));
    }

    #[test]
    fn glyphs_have_expected_shapes() {
        assert_eq!(glyph('A')[0], 0b01110);
        assert_eq!(glyph('a'), glyph('A'));
        assert_eq!(glyph(' '), [0; 7]);
        assert_eq!(text_width("DABS", 2), 4 * 12 - 2);
        assert_eq!(text_width("", 2), 0);
    }
}

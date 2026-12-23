//! The texture on the panels of chili-shell, standing still and fainter: a lattice, waves of dots
//! and noise under the files, and the lines of a screen on the frame around them.
use iced::Color;
use iced::widget::image::Handle;
use std::cell::RefCell;
use std::collections::HashMap;

/// The texture is made in squares, so a window that grows only needs some more of them.
pub const TILE: u32 = 512;
/// Pixels between the points of the lattice.
const LATTICE: u32 = 8;
/// How much the noise covers at most.
const NOISE: f32 = 0.02;
/// How much the points of the lattice and the waves cover.
const POINT: f32 = 0.4;
const WAVE: f32 = 0.35;
/// Pixels from one line of the frame to the next, and how much a line covers.
const LINES: u32 = 4;
const LINE: f32 = 0.3;

/// What is under the texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Files,
    Frame,
}

type Colors = [[u8; 4]; 2];

#[derive(Default)]
struct Cache {
    colors: Colors,
    tiles: HashMap<(Place, u32, u32), Handle>,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::default();
}

/// One square, counted from the top left corner of the window.
pub fn tile(place: Place, dots: Color, noise: Color, column: u32, row: u32) -> Handle {
    let colors = [dots.into_rgba8(), noise.into_rgba8()];
    CACHE.with_borrow_mut(|cache| {
        if cache.colors != colors {
            *cache = Cache { colors, tiles: HashMap::new() };
        }
        let make = || Handle::from_rgba(TILE, TILE, pixels(place, colors, column, row));
        cache.tiles.entry((place, column, row)).or_insert_with(make).clone()
    })
}

fn pixels(place: Place, [dots, noise]: Colors, column: u32, row: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((TILE * TILE * 4) as usize);
    let (left, top) = (column * TILE, row * TILE);
    let mut waves = vec![false; (TILE / 2) as usize];
    for y in top..top + TILE {
        if y % 2 == 0 {
            for (wave, x) in waves.iter_mut().zip((left..).step_by(2)) {
                *wave = covered(x / 2, y / 2, 0.34 * rings(x as f32, y as f32));
            }
        }
        for x in left..left + TILE {
            let (color, alpha) = if place == Place::Frame {
                if y % LINES == 0 { (dots, LINE) } else { (noise, random(x, y) * NOISE * 0.5) }
            } else if x % LATTICE == 0 && y % LATTICE == 0 {
                (dots, POINT)
            } else if waves[((x - left) / 2) as usize] {
                (dots, WAVE)
            } else {
                (noise, random(x, y) * NOISE)
            };
            out.extend([color[0], color[1], color[2], (alpha * 255.0) as u8]);
        }
    }
    out
}

/// Two sources of waves that disturb each other.
fn rings(x: f32, y: f32) -> f32 {
    let first = ((x - 150.0).hypot(y - 1300.0) * 0.11).sin();
    let second = ((x - 1000.0).hypot(y + 300.0) * 0.13).sin();
    let t = ((first * second - 0.25) / 0.75).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Whether an ordered pattern that covers this share has a dot here.
fn covered(x: u32, y: u32, share: f32) -> bool {
    const ORDER: [[f32; 4]; 4] = [[0.0, 8.0, 2.0, 10.0], [12.0, 4.0, 14.0, 6.0], [3.0, 11.0, 1.0, 9.0], [15.0, 7.0, 13.0, 5.0]];
    ORDER[(y % 4) as usize][(x % 4) as usize] / 16.0 + 0.03 < share
}

fn random(x: u32, y: u32) -> f32 {
    let mut n = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
    n = (n ^ (n >> 12)).wrapping_mul(0x297a_2d39);
    ((n ^ (n >> 15)) & 0xffff) as f32 / 65535.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_stays_faint() {
        let colors = [[40, 40, 44, 255], [235, 233, 255, 255]];
        let made = pixels(Place::Files, colors, 1, 0);
        assert_eq!(made.len(), (TILE * TILE * 4) as usize);
        assert_eq!(made[..4], [40, 40, 44, 102]);
        let dots = made.chunks(4).filter(|p| p[0] == 40).count() as f32 / (TILE * TILE) as f32;
        assert!((0.02..0.2).contains(&dots), "{dots}");
        assert!(made.chunks(4).all(|p| p[0] == 40 || p[3] <= 5));
        let frame = pixels(Place::Frame, colors, 1, 0);
        let lines = frame.chunks(4).filter(|p| p[0] == 40).count() as u32;
        assert_eq!(lines, TILE * TILE / LINES);
        assert!(frame.chunks(4).all(|p| p[3] <= 77));
    }
}

//! The texture on the panels of chili-shell, standing still and fainter: a lattice, waves of dots
//! and noise under the files, and only noise on the frame around them, as on the cards there.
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
/// How far the noise of the frame goes from its color, of 255.
const ROUGH: f32 = 15.0;

type Colors = [[u8; 4]; 2];

#[derive(Default)]
struct Cache {
    colors: Colors,
    tiles: HashMap<(u32, u32), Handle>,
    /// The noise for a brightness. It has no pattern, so one square does for all places.
    rough: Option<(u8, Handle)>,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::default();
}

/// One square, counted from the top left corner of the window.
pub fn tile(dots: Color, noise: Color, column: u32, row: u32) -> Handle {
    let colors = [dots.into_rgba8(), noise.into_rgba8()];
    CACHE.with_borrow_mut(|cache| {
        if cache.colors != colors {
            (cache.colors, cache.tiles) = (colors, HashMap::new());
        }
        let make = || Handle::from_rgba(TILE, TILE, pixels(colors, column, row));
        cache.tiles.entry((column, row)).or_insert_with(make).clone()
    })
}

/// Noise for a plate of this color, as bright on the whole as the plate is.
pub fn rough(plate: Color) -> Handle {
    let level = (255.0 * (0.299 * plate.r + 0.587 * plate.g + 0.114 * plate.b)) as u8;
    CACHE.with_borrow_mut(|cache| match &cache.rough {
        Some((made, handle)) if *made == level => handle.clone(),
        _ => {
            let handle = Handle::from_rgba(TILE, TILE, noise(level));
            cache.rough = Some((level, handle.clone()));
            handle
        }
    })
}

/// White where it is brighter than the plate, and black where it is darker.
fn noise(level: u8) -> Vec<u8> {
    let level = f32::from(level);
    let mut out = Vec::with_capacity((TILE * TILE * 4) as usize);
    for y in 0..TILE {
        for x in 0..TILE {
            let far = ROUGH * (random(x, y) - 0.5 + 0.6 * (random(x / 2 + TILE, y / 2) - 0.5));
            let (color, room) = if far > 0.0 { (255, 255.0 - level) } else { (0, level) };
            let alpha = (far.abs() / room.max(1.0)).min(0.8);
            out.extend([color, color, color, (alpha * 255.0).round() as u8]);
        }
    }
    out
}

fn pixels([dots, noise]: Colors, column: u32, row: u32) -> Vec<u8> {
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
            let (color, alpha) = if x % LATTICE == 0 && y % LATTICE == 0 {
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
        let made = pixels(colors, 1, 0);
        assert_eq!(made.len(), (TILE * TILE * 4) as usize);
        assert_eq!(made[..4], [40, 40, 44, 102]);
        let dots = made.chunks(4).filter(|p| p[0] == 40).count() as f32 / (TILE * TILE) as f32;
        assert!((0.02..0.2).contains(&dots), "{dots}");
        assert!(made.chunks(4).all(|p| p[0] == 40 || p[3] <= 5));
    }

    #[test]
    fn noise_keeps_the_brightness_of_the_plate() {
        for level in [20, 40, 128, 230] {
            let shown = |p: &[u8]| {
                let alpha = f32::from(p[3]) / 255.0;
                f32::from(p[0]) * alpha + f32::from(level) * (1.0 - alpha)
            };
            let made = noise(level);
            let count = (TILE * TILE) as f32;
            let mean = made.chunks(4).map(shown).sum::<f32>() / count;
            assert!((mean - f32::from(level)).abs() < 1.0, "{mean}, not {level}");
            let spread = (made.chunks(4).map(|p| (shown(p) - mean).powi(2)).sum::<f32>() / count).sqrt();
            assert!((4.0..8.0).contains(&spread), "{spread} on {level}");
        }
    }
}

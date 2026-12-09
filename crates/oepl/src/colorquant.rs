//! `ESP32_AP-Flasher/include/colorquant.h` (OpenEPaperLink `fb76dc8`): "Conversion of an RGB565
//! image to the colours of a tag, used by spr2color() in makeimage.cpp."
//!
//! Ported: `distance`, `isGrey`, `isColoured`, `orderedMix`, `quantizeImage` with all three
//! dither modes. Not ported: the packed-index output of `quantizeImage` (`:224-239`, bpp 3, 4 and
//! `BPP_PACKED_2BIT`); tag types 57, 58 and 69 have bpp 1 or 2 (bit planes).

/// `struct QuantColor` (`:12-14`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuantColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// `struct QuantParams` (`:16-30`), without `packedTwoBit` (packed output not ported)
pub struct QuantParams<'a> {
    /// "output size (sprite size, swapped for a 90/270 degree buffer)"
    pub bufw: u16,
    pub bufh: u16,
    /// "0..3, how the sprite is read"
    pub rotate: u8,
    pub bpp: u8,
    /// "0 none, 1 Burkes error diffusion, 2 ordered"
    pub dither: u8,
    /// "palette entries dither 0/1 may choose from"
    pub num_colors: u8,
    /// "dither 2 always uses all of them"
    pub palette: &'a [QuantColor],
    /// "RGB565 of the colour each palette entry stands for (pure red for the red ink), or null."
    pub exact: Option<&'a [u16]>,
}

/// `struct Error` (`:34-36`)
#[derive(Clone, Copy, Default)]
struct Error {
    r: i32,
    g: i32,
    b: i32,
}

/// `distance` (`:41-45`): "Weighted squared distance 3*dr^2 + 5.47*dg^2 + 1.53*db^2 ... Computed
/// times 100 in integers"; "A grey pixel never maps to a coloured palette entry (UINT32_MAX)."
fn distance(
    r: i32,
    g: i32,
    b: i32,
    pixel_grey: bool,
    p: QuantColor,
    palette_coloured: bool,
) -> u32 {
    if pixel_grey && palette_coloured {
        return u32::MAX;
    }
    let (dr, dg, db) = (r - p.r as i32, g - p.g as i32, b - p.b as i32);
    300u32
        .wrapping_mul(dr.wrapping_mul(dr) as u32)
        .wrapping_add(547u32.wrapping_mul(dg.wrapping_mul(dg) as u32))
        .wrapping_add(153u32.wrapping_mul(db.wrapping_mul(db) as u32))
        / 100
}

/// `isGrey` (`:47`)
fn is_grey(r: i32, g: i32, b: i32) -> bool {
    (r - g).abs() < 20 && (b - g).abs() < 20
}

/// `isColoured` (`:48`)
fn is_coloured(c: QuantColor) -> bool {
    (c.r as i32 - c.g as i32).abs() > 20 || (c.b as i32 - c.g as i32).abs() > 20
}

/// `struct OrderedMix` (`:51-53`): "the two closest palette colours, and how to mix them (0 = only
/// c1 .. 4 = only c2)"
#[derive(Clone, Copy, Default)]
struct OrderedMix {
    c1: u8,
    c2: u8,
    level: u8,
}

/// `orderedMix` (`:55-99`)
fn ordered_mix(r: i32, g: i32, b: i32, p: &QuantParams, coloured: &[bool]) -> OrderedMix {
    let grey = is_grey(r, g, b);
    let (mut closest, mut second) = (-1i32, -1i32);
    let (mut closest_dist, mut second_dist) = (u32::MAX, u32::MAX);
    let (mut closest_set, mut second_set) = (false, false);
    for (i, &pc) in p.palette.iter().enumerate() {
        let d = distance(r, g, b, grey, pc, coloured[i]);
        if !closest_set || d < closest_dist {
            second = closest;
            second_dist = closest_dist;
            second_set = closest_set;
            closest = i as i32;
            closest_dist = d;
            closest_set = true;
        } else if !second_set || d < second_dist {
            second = i as i32;
            second_dist = d;
            second_set = true;
        }
    }
    if closest != -1 && second != -1 {
        let (a, c) = (p.palette[second as usize], p.palette[closest as usize]);
        let rgb = |q: QuantColor| ((q.r as u32) << 16) | ((q.g as u32) << 8) | q.b as u32;
        if rgb(a) > rgb(c) {
            std::mem::swap(&mut closest, &mut second);
            std::mem::swap(&mut closest_dist, &mut second_dist);
        }
    }
    // "In float against double thresholds, as before"
    let (d1, d2) = (closest_dist as f32, second_dist as f32);
    let weight = (d1 / (d1 + d2)) as f64;
    let level = if weight <= 0.03 {
        0
    } else if weight < 0.30 {
        1
    } else if weight < 0.70 {
        2
    } else if weight < 0.97 {
        3
    } else {
        4
    };
    OrderedMix {
        c1: closest as u8,
        c2: second as u8,
        level,
    }
}

/// `quantizeImage` (`:108-272`), bit planes only: "Convert an image to palette indices, written as
/// bit planes". `read_pixel(x, y)` is "RGB565 of the source image". Returns "true if a pixel got
/// palette index 2 or 3".
pub fn quantize_image(
    p: &QuantParams,
    read_pixel: impl Fn(i64, i64) -> u16,
    mut plane0: Option<&mut [u8]>,
    mut plane1: Option<&mut [u8]>,
) -> bool {
    let (bufw, bufh) = (p.bufw as i64, p.bufh as i64);
    let row_bytes = (bufw + 7) / 8;
    let mut has_red = false;

    let coloured: Vec<bool> = p.palette.iter().map(|&c| is_coloured(c)).collect();
    let exact_count = match p.exact {
        Some(_) if p.dither == 2 => p.palette.len(),
        Some(_) => p.num_colors as usize,
        None => 0,
    };

    // "Burkes error, in 1/32 ... two pixels of margin on both sides"
    let w4 = (bufw + 4) as usize;
    let (mut err_old, mut err_new) = if p.dither == 1 {
        (
            Some(vec![Error::default(); w4]),
            Some(vec![Error::default(); w4]),
        )
    } else {
        (None, None)
    };

    let mut cached_rgb: i32 = -1;
    let mut cached_exact: i32 = -1;
    let mut cached_mix = OrderedMix::default();
    let mut cached_mix_rgb: i32 = -1;

    for y in 0..bufh {
        // "Burkes runs serpentine: odd rows right to left"
        let reverse = err_old.is_some() && y % 2 != 0;
        let dir: i64 = if reverse { -1 } else { 1 };
        if let Some(n) = err_new.as_mut() {
            n.fill(Error::default());
        }
        for i in 0..bufw {
            let x = if reverse { bufw - 1 - i } else { i };
            let v = match p.rotate {
                0 => read_pixel(x, y),
                1 => read_pixel(y, bufw - 1 - x),
                2 => read_pixel(bufw - 1 - x, bufh - 1 - y),
                3 => read_pixel(bufh - 1 - y, x),
                _ => 0,
            };
            // "RGB565 to RGB888, like Color(uint16_t)"
            let vi = v as i32;
            let r = ((vi >> 8) & 0xF8) | ((vi >> 13) & 0x07);
            let g = ((vi >> 3) & 0xFC) | ((vi >> 9) & 0x03);
            let b = ((vi << 3) & 0xF8) | ((vi >> 2) & 0x07);

            if vi != cached_rgb {
                cached_rgb = vi;
                cached_exact = -1;
                if let Some(exact) = p.exact {
                    if let Some(c) = exact[..exact_count].iter().position(|&e| e == v) {
                        cached_exact = c as i32;
                    }
                }
            }

            let mut best: usize = 0;
            let mut e = Error::default();
            if cached_exact >= 0 {
                // "the tag's own colour: that ink, and the error that came in stops here"
                best = cached_exact as usize;
            } else if p.dither == 2 {
                if vi != cached_mix_rgb {
                    cached_mix = ordered_mix(r, g, b, p, &coloured);
                    cached_mix_rgb = vi;
                }
                let checker = (x + y) % 2 != 0;
                let sparse = y % 2 != 0 && (y / 2 + x) % 2 != 0;
                let (c1, c2) = (cached_mix.c1 as usize, cached_mix.c2 as usize);
                best = match cached_mix.level {
                    0 => c1,
                    1 => {
                        if sparse {
                            c2
                        } else {
                            c1
                        }
                    }
                    2 => {
                        if checker {
                            c2
                        } else {
                            c1
                        }
                    }
                    3 => {
                        if sparse {
                            c1
                        } else {
                            c2
                        }
                    }
                    _ => c2,
                };
            } else if p.dither <= 1 {
                let grey = is_grey(r, g, b);
                // "the carried error, rounded to whole units"
                let carried = err_old.as_ref().map(|o| o[(x + 2) as usize]);
                let (er, eg, eb) = match carried {
                    Some(c) => (
                        r + ((c.r + 16) >> 5),
                        g + ((c.g + 16) >> 5),
                        b + ((c.b + 16) >> 5),
                    ),
                    None => (r, g, b),
                };
                let mut best_dist = distance(er, eg, eb, grey, p.palette[0], coloured[0]);
                for c in 1..p.num_colors as usize {
                    if best_dist == 0 {
                        break;
                    }
                    let d = distance(er, eg, eb, grey, p.palette[c], coloured[c]);
                    if d < best_dist {
                        best_dist = d;
                        best = c;
                    }
                }
                if err_old.is_some() {
                    let pc = p.palette[best];
                    e = Error {
                        r: er - pc.r as i32,
                        g: eg - pc.g as i32,
                        b: eb - pc.b as i32,
                    };
                    let m = e.r.abs().max(e.g.abs().max(e.b.abs()));
                    if m > 255 {
                        let scale = 255.0f32 / m as f32;
                        e.r = (e.r as f32 * scale) as i32;
                        e.g = (e.g as f32 * scale) as i32;
                        e.b = (e.b as f32 * scale) as i32;
                    }
                }
            }

            let mask = 1u8 << (7 - (x % 8));
            let byte_index = (y * row_bytes + x / 8) as u32 as usize;
            if best >= 2 {
                has_red = true;
            }
            if let Some(p0) = plane0.as_deref_mut() {
                if best == 1 || best == 3 {
                    p0[byte_index] |= mask;
                }
            }
            if let Some(p1) = plane1.as_deref_mut() {
                if best == 2 || best == 3 {
                    p1[byte_index] |= mask;
                }
            }

            if let (Some(old), Some(new)) = (err_old.as_mut(), err_new.as_mut()) {
                if (e.r | e.g | e.b) != 0 {
                    // "Burkes, in 1/32:   .  X  8  4 / 2  4  8  4  2 (mirrored on right-to-left rows)"
                    let add = |t: &mut Error, w: i32| {
                        t.r += e.r * w;
                        t.g += e.g * w;
                        t.b += e.b * w;
                    };
                    let cur = x + 2;
                    add(&mut old[(cur + dir) as usize], 8);
                    add(&mut old[(cur + 2 * dir) as usize], 4);
                    for (k, w) in [(-2, 2), (-1, 4), (0, 8), (1, 4), (2, 2)] {
                        add(&mut new[(cur + k) as usize], w);
                    }
                }
            }
        }
        if let (Some(old), Some(new)) = (err_old.as_mut(), err_new.as_mut()) {
            std::mem::swap(old, new);
        }
    }
    has_red
}

//! Inverse sampling of an app-owned, premultiplied sRGBA material tile.
//! The native probe uses the same mapping without relief as a negative control.

use egui::{Color32, ColorImage, Pos2, Rect, Vec2, vec2};

/// Time law shared by the live Z thumb and the independent shader reference.
/// Zero acceleration at each end keeps the first/last 120 Hz sample near stock.
pub fn volume_lift(from: f32, to: f32, elapsed: f32) -> f32 {
    if !from.is_finite() || !to.is_finite() || !elapsed.is_finite() {
        return 0.0;
    }
    let t = (elapsed / 0.18).clamp(0.0, 1.0);
    let eased = t * t * t * (t * (6.0 * t - 15.0) + 10.0);
    egui::lerp(from.clamp(0.0, 1.0)..=to.clamp(0.0, 1.0), eased.clamp(0.0, 1.0))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    /// Points relative to the tile.
    pub rect: Rect,
    pub radius: f32,
    /// 0 at rest, 1 fully held, on the same 180 ms law as the volume thumb.
    pub lift: f32,
    pub panel: bool,
    pub dark: bool,
}

/// The flat stock frame carried by a control lens. At rest nothing else is drawn on the body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finish {
    pub fill: Color32,
    pub edge: Color32,
}

impl Lens {
    /// Inverse ray displacement in points and xy components of the surface normal.
    pub fn ray(self, point: Pos2) -> (Vec2, Vec2) {
        let half = self.rect.size() * 0.5;
        let panel = self.panel;
        let (height, gap, dome, bevel) = if panel { (18.0, 28.0, 0.9, 32.0) } else { (5.0, 12.0, 0.8, 11.0) };
        // A full-height plate folds the mapping on short buttons and one-row menus.
        // Scale all physical lengths together to preserve the shoulder curvature.
        let size = (self.rect.size().min_elem() / if panel { 100.0 } else { 28.0 }).min(1.0);
        let bevel = bevel * size;
        // Small icons rise a little less. The limit changes smoothly, because the plate grows while it is held.
        let rise = 0.12 + 0.03 * ((self.rect.width() - 36.0) / 8.0).clamp(0.0, 1.0);
        let k = size * if panel { 1.07 } else { 1.0 + rise * self.lift };
        let p = point - self.rect.center();
        // Differentiate the product of two rounded shoulders and a shallow dome.
        // Using one nearest edge instead would put a crease across each corner.
        let side = |q: f32, h: f32| {
            let b = h.min(bevel);
            let u = (1.0 - (h - q.abs()) / b).clamp(0.0, 1.0);
            (1.0 - u * u, -2.0 * q.signum() * u / b, (1.0 - (q / h).powi(2)).max(0.0), -2.0 * q / (h * h))
        };
        let (sx, gx, dx, rx) = side(p.x, half.x);
        let (sy, gy, dy, ry) = side(p.y, half.y);
        let top = 1.0 - dome + dome * dx * dy;
        let z = height * k * sx * sy * top;
        let slope = height * k * vec2(sy * (gx * top + sx * dome * rx * dy), sx * (gy * top + sy * dome * ry * dx));
        let cos = (1.0 + slope.length_sq()).sqrt().recip();
        let normal = -slope * cos;
        // Snell's law for a vertical incoming ray, index of refraction 1.5.
        let eta = 1.0 / 1.5;
        let bend = eta * cos - (1.0 - eta * eta * (1.0 - cos * cos)).sqrt();
        (normal * (bend * (z + gap * k) / (eta - bend * cos)), normal)
    }

    /// Inside distance to the rounded outline, in points.
    fn inside(self, at: Pos2) -> f32 {
        let half = self.rect.size() * 0.5;
        let radius = self.radius.min(half.min_elem());
        let q = (at - self.rect.center()).abs() - half + Vec2::splat(radius);
        radius - q.max(Vec2::ZERO).length() - q.max_elem().min(0.0)
    }

    /// Return a source-over tile. Without a finish it holds only the bent material.
    pub fn render(self, source: &ColorImage, scale: f32, finish: Option<Finish>) -> ColorImage {
        let mut result = ColorImage::filled(source.size, Color32::TRANSPARENT);
        let matte = crate::ui::theme::palette(self.dark, false, Default::default(), false).base;
        let half = self.rect.size() * 0.5;
        let shoulder = half.min_elem().min(13.0);
        let flat = half - Vec2::splat(shoulder);
        let t = self.lift;
        let cover = |inside: f32| (0.5 + inside * scale).clamp(0.0, 1.0);
        // The volume thumb's neutral depth and light hairline, and a tint as clear. No white rim.
        let body = finish.map(|f| {
            let fill = blend_toward(f.fill, held_fill(self.dark), t);
            let edge = if self.dark { f.edge.gamma_multiply(1.0 - t) } else { blend_toward(f.edge, held_edge(f), t) };
            (fill, edge)
        });
        for (i, pixel) in result.pixels.iter_mut().enumerate() {
            let xy = vec2((i % source.width()) as f32, (i / source.width()) as f32);
            let at = ((xy + Vec2::splat(0.5)) / scale).to_pos2();
            let inside = self.inside(at);
            let coverage = cover(inside);
            if coverage == 0.0 {
                continue;
            }
            let mut face = overlay(source.pixels[i], sample(source, xy + self.ray(at).0 * scale), matte);
            if let Some((fill, edge)) = body {
                face = face.blend(fill);
                if t > 0.0 {
                    // Lit from the upper left and fading in from the centre, like the thumb.
                    let p = at - self.rect.center();
                    let v = (p - p.clamp(-flat, flat)) / shoulder;
                    let depth = -(0.6 * v.x + 0.8 * v.y) * v.length().min(1.0) * t;
                    face = face.blend(if depth > 0.0 {
                        Color32::from_white_alpha((14.0 * depth).round() as u8)
                    } else {
                        Color32::from_black_alpha((-30.0 * depth).round() as u8)
                    });
                }
                face = face.blend(edge.gamma_multiply(1.0 - cover(inside - 1.0)));
            }
            *pixel = face.gamma_multiply(coverage);
        }
        result
    }
}

/// A popup made of the app's own material behind it: bent at the rim, softened and
/// veiled. It stays translucent, so the native backdrop shows through as it does around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Panel {
    /// Pixel-aligned panel rectangle in points. The tile covers exactly this area.
    pub rect: Rect,
    pub radius: f32,
    pub dark: bool,
    /// 0 is the untouched material, 1 the settled popup.
    pub opacity: f32,
}

impl Panel {
    /// Blur radius of the material in points.
    pub(super) const SOFTEN: f32 = 8.0;

    /// Share of the neutral popup colour. Text keeps 4.5:1 over the measured Acrylic extremes.
    pub(super) fn veil(dark: bool) -> f32 {
        if dark { 0.52 } else { 0.35 }
    }

    /// The drop shadow around the panel. It continues in the rounded-off corners of the tile.
    pub(super) const SHADOW_BLUR: f32 = 7.0;
    pub(super) const SHADOW_DROP: f32 = 2.0;

    pub(super) fn shade(dark: bool) -> u8 {
        if dark { 65 } else { 26 }
    }

    /// The material as it is and blurred, both at `scale` pixels per point.
    pub(super) fn soften(source: ColorImage, scale: f32) -> [ColorImage; 2] {
        let soft = blur(&source, Self::SOFTEN * scale);
        [source, soft]
    }

    /// The images cover `area` in points at `scale` pixels per point, usually much coarser than the tile.
    pub(super) fn render(
        self,
        size: [usize; 2],
        [source, soft]: &[ColorImage; 2],
        area: Rect,
        scale: f32,
    ) -> ColorImage {
        let lens = Lens { rect: self.rect, radius: self.radius, lift: 0.0, panel: true, dark: self.dark };
        let backing = crate::ui::theme::palette(self.dark, false, Default::default(), false).surface_strong;
        let backing = backing.to_array().map(f32::from);
        let step = self.rect.size() / vec2(size[0] as f32, size[1] as f32);
        let mut result = ColorImage::filled(size, Color32::TRANSPARENT);
        for (i, pixel) in result.pixels.iter_mut().enumerate() {
            let xy = vec2((i % size[0]) as f32 + 0.5, (i / size[0]) as f32 + 0.5);
            let at = self.rect.min + xy * step;
            let uv = |p: Pos2| (p - area.min) * scale - Vec2::splat(0.5);
            let inside = (0.5 + lens.inside(at) / step.x).clamp(0.0, 1.0);
            let coverage = inside * self.opacity;
            let mut rgba = [0.0; 4];
            if coverage > 0.0 {
                rgba = mix(sample(soft, uv(at + lens.ray(at).0)), backing, Self::veil(self.dark));
            }
            if coverage < 1.0 {
                // The material that belongs in a rounded-off corner, or below a fading popup.
                rgba = mix(sample(source, uv(at)), rgba, coverage);
            }
            if inside < 1.0 {
                let depth = lens.inside(at - vec2(0.0, Self::SHADOW_DROP)) / Self::SHADOW_BLUR;
                let shade = f32::from(Self::shade(self.dark)) / 255.0 * (0.5 + depth).clamp(0.0, 1.0);
                rgba = mix(rgba, [0.0, 0.0, 0.0, 255.0], shade * (1.0 - inside) * self.opacity);
            }
            let [r, g, b, a] = rgba.map(|v| (v + 0.5) as u8);
            *pixel = Color32::from_rgba_premultiplied(r, g, b, a);
        }
        result
    }
}

/// Unlike the thumb, a held plate has a label on it. On dark glass a grey nearly as light as the
/// thumb's white over an ordinary window keeps that label readable over a bright one.
fn held_fill(dark: bool) -> Color32 {
    if dark { Color32::from_rgba_unmultiplied(142, 142, 142, 48) } else { Color32::from_white_alpha(56) }
}

fn held_edge(finish: Finish) -> Color32 {
    if finish.edge.a() == 0 { Color32::TRANSPARENT } else { Color32::from_black_alpha(56) }
}

fn blend_toward(a: Color32, b: Color32, t: f32) -> Color32 {
    let [r, g, b, a] = mix(a.to_array().map(f32::from), b.to_array().map(f32::from), t).map(|v| v.round() as u8);
    Color32::from_rgba_premultiplied(r, g, b, a)
}

fn mix(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    std::array::from_fn(|c| a[c] + t * (b[c] - a[c]))
}

pub(super) fn sample(image: &ColorImage, uv: Vec2) -> [f32; 4] {
    let u = uv.x.clamp(0.0, (image.width() - 1) as f32);
    let v = uv.y.clamp(0.0, (image.height() - 1) as f32);
    let (x, y) = (u as usize, v as usize);
    let (right, bottom) = ((x + 1).min(image.width() - 1), (y + 1).min(image.height() - 1));
    let at = |x, y| image[(x, y)].to_array().map(f32::from);
    // Both are non-negative. Subtracting avoids a library call per channel mix.
    let (fx, fy) = (u - x as f32, v - y as f32);
    let line = |row| mix(at(x, row), at(right, row), fx);
    mix(line(y), line(bottom), fy)
}

// Repainting translucent material over itself would count the window tint twice.
// Solve out.rgb = over.rgb + here.rgb * keep, retaining as much of the original
// transparency as premultiplied source-over permits. It cannot subtract alpha.
// Calibrate the delta on the solid Classic base. This reference is never drawn.
pub(super) fn overlay(here: Color32, sample: [f32; 4], matte: Color32) -> Color32 {
    let [r, g, b, a] = sample.map(|v| v.round() as u8);
    let reference = matte.blend(here);
    let goal = matte.blend(Color32::from_rgba_premultiplied(r, g, b, a));
    let [r, g, b, _] = goal.to_array();
    if reference.to_array() == [r, g, b, 255] && here.a() == a {
        return Color32::TRANSPARENT;
    }
    if here.a() == 255 || a == 255 {
        return Color32::from_rgb(r, g, b);
    }
    let mut keep = f32::from(255 - a) / f32::from(255 - here.a());
    for (from, to) in reference.to_array()[..3].iter().copied().zip([r, g, b]) {
        if from > to {
            keep = keep.min(f32::from(to) / f32::from(from));
        } else if from < to {
            keep = keep.min(f32::from(255 - to) / f32::from(255 - from));
        }
    }
    let k = (255.0 * keep.min(1.0)) as u8;
    // Account for the two 8-bit blends in display order, including alpha rounding.
    let base = matte.blend(here.blend(Color32::from_black_alpha(255 - k)));
    let channel = |goal: u8, from: u8| goal.saturating_sub(from).min(255 - k);
    Color32::from_rgba_premultiplied(channel(r, base.r()), channel(g, base.g()), channel(b, base.b()), 255 - k)
}

fn gaussian(sigma: f32) -> Vec<f32> {
    let radius = (3.0 * sigma).ceil() as isize;
    let mut weights: Vec<_> = (-radius..=radius).map(|i| (-0.5 * (i as f32 / sigma).powi(2)).exp()).collect();
    let sum: f32 = weights.iter().sum();
    for weight in &mut weights {
        *weight /= sum;
    }
    weights
}

// A separable Gaussian on the bounded, padded popup tile only. It reruns when a
// meter moves under an open menu, so whole rows are summed one weight at a time.
fn blur(source: &ColorImage, sigma: f32) -> ColorImage {
    let weights = gaussian(sigma);
    let radius = weights.len() / 2;
    let [w, h] = source.size;
    if w == 0 || h == 0 {
        return source.clone();
    }
    let pass = |src: &ColorImage, vertical: bool| {
        let texels: Vec<[f32; 4]> = src.pixels.iter().map(|p| p.to_array().map(f32::from)).collect();
        let mut dst = src.clone();
        let mut sums = vec![[0.0_f32; 4]; w];
        let mut padded = vec![[0.0_f32; 4]; w + 2 * radius];
        for (y, out) in dst.pixels.chunks_exact_mut(w).enumerate() {
            if !vertical {
                let row = &texels[y * w..][..w];
                padded[..radius].fill(row[0]);
                padded[radius..][..w].copy_from_slice(row);
                padded[radius + w..].fill(row[w - 1]);
            }
            sums.fill([0.0; 4]);
            for (k, &weight) in weights.iter().enumerate() {
                let line = if vertical {
                    &texels[(y + k).saturating_sub(radius).min(h - 1) * w..][..w]
                } else {
                    &padded[k..][..w]
                };
                for (sum, texel) in sums.iter_mut().zip(line) {
                    for c in 0..4 {
                        sum[c] += texel[c] * weight;
                    }
                }
            }
            for (px, sum) in out.iter_mut().zip(&sums) {
                let [r, g, b, a] = sum.map(|v| (v + 0.5) as u8);
                *px = Color32::from_rgba_premultiplied(r, g, b, a);
            }
        }
        dst
    };
    pass(&pass(source, false), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    /// The original per-pixel blur, kept as the exact reference.
    fn direct_blur(source: &ColorImage, sigma: f32) -> ColorImage {
        let weights = gaussian(sigma);
        let radius = (weights.len() / 2) as isize;
        let pass = |src: &ColorImage, stride: usize, length: usize| {
            let mut dst = ColorImage::filled(src.size, Color32::TRANSPARENT);
            for (i, out) in dst.pixels.iter_mut().enumerate() {
                let at = (i / stride) % length;
                let mut acc = [0.0; 4];
                for (offset, weight) in (-radius..=radius).zip(&weights) {
                    let j = at.saturating_add_signed(offset).min(length - 1);
                    let sample = src.pixels[i - at * stride + j * stride];
                    for (c, v) in sample.to_array().into_iter().enumerate() {
                        acc[c] += f32::from(v) * weight;
                    }
                }
                let [r, g, b, a] = acc.map(|v| v.round() as u8);
                *out = Color32::from_rgba_premultiplied(r, g, b, a);
            }
            dst
        };
        pass(&pass(source, 1, source.width()), source.width(), source.height())
    }

    #[test]
    fn row_blur_matches_the_direct_blur_exactly() {
        for (size, sigma) in [([396, 139], 3.6), ([57, 31], 3.6), ([9, 40], 1.8), ([1, 5], 3.6), ([5, 1], 3.6)] {
            let mut seed = 0x2545_f491_u32;
            let mut image = ColorImage::filled(size, Color32::from_rgba_premultiplied(6, 6, 8, 96));
            for (i, px) in image.pixels.iter_mut().enumerate() {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                if i % 3 != 0 {
                    let [r, g, b, a] = seed.to_le_bytes();
                    *px = Color32::from_rgba_premultiplied(r.min(a), g.min(a), b.min(a), a);
                }
            }
            assert_eq!(blur(&image, sigma).pixels, direct_blur(&image, sigma).pixels, "{size:?}");
        }
        for size in [[0, 0], [0, 4], [4, 0]] {
            assert_eq!(blur(&ColorImage::new(size, vec![]), 3.6).size, size);
        }
    }

    /// Acrylic over a pure white (dark theme) or pure black (light theme) window, from native captures.
    fn worst_acrylic(dark: bool) -> Color32 {
        Color32::from_gray(if dark { 146 } else { 137 })
    }

    fn luminance(c: Color32) -> f32 {
        let [r, g, b] = [c.r(), c.g(), c.b()].map(egui::ecolor::linear_f32_from_gamma_u8);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    #[test]
    fn the_popup_is_translucent_and_its_text_stays_readable_over_the_measured_extremes() {
        use crate::{settings::Accent, ui::clear_controls::MenuRows, ui::theme};
        let (w, h) = (382, 116);
        let area = Rect::from_min_size(Pos2::ZERO, vec2(w as f32 + 48.0, h as f32 + 48.0));
        let rect = Rect::from_min_size(pos2(24.0, 24.0), vec2(w as f32, h as f32));
        for dark in [true, false] {
            let mut worst = (f32::MAX, String::new());
            for accent in Accent::ALL {
                let p = theme::palette(dark, true, accent, false);
                // The rail that differs most from the text's ground sweeps the list, the others lie where it is worst.
                let extreme = accent == if dark { Accent::White } else { Accent::Black };
                for top in (2..area.height() as usize / 2 - 3).step_by(3).filter(|top| extreme || *top == 17) {
                    let material = p.base.blend(p.card);
                    let width = area.width() as usize / 2;
                    let mut source = ColorImage::filled([width, area.height() as usize / 2], material);
                    // A full volume rail with its hairline, three source rows high, below any part of the list.
                    for px in &mut source.pixels[top * width..(top + 3) * width] {
                        *px = px.blend(p.track).blend(p.accent);
                    }
                    let panel = Panel { rect, radius: 12.0, dark, opacity: 1.0 };
                    let tile = panel.render([w, h], &Panel::soften(source, 0.5), area, 0.5);
                    // Three rows of a list, each as deep as its text, with the strongest tint a row can have.
                    for row in [11, 16, 21, 49, 54, 59, 87, 92, 97] {
                        for x in (14..w - 14).step_by(25) {
                            let px = tile[(x, row)];
                            assert!((90..=235).contains(&px.a()), "dark={dark}: alpha {} at {x}, {row}", px.a());
                            let tint = p.text.gamma_multiply(MenuRows::HELD / 255.0);
                            let ground = worst_acrylic(dark).blend(px).blend(tint);
                            let (ink, under) = (luminance(p.text), luminance(ground));
                            let ratio = (ink.max(under) + 0.05) / (ink.min(under) + 0.05);
                            if ratio < worst.0 {
                                worst = (ratio, format!("{accent:?} at {x}, {row} on {ground:?}, rail at {top}"));
                            }
                        }
                    }
                }
            }
            println!("popup dark={dark}: worst label contrast {:.2}, {}", worst.0, worst.1);
            assert!(worst.0 >= 4.5, "dark={dark}: {:.2}, {}", worst.0, worst.1);
        }
    }

    #[test]
    fn a_fading_popup_starts_as_the_exact_material_and_keeps_it_in_the_corners() {
        let material = Color32::from_rgba_premultiplied(20, 20, 22, 105);
        let area = Rect::from_min_size(Pos2::ZERO, vec2(168.0, 128.0));
        let rect = area.shrink(24.0);
        let source = ColorImage::filled([84, 64], material);
        let draw = |opacity| {
            Panel { rect, radius: 12.0, dark: true, opacity }.render(
                [120, 80],
                &Panel::soften(source.clone(), 0.5),
                area,
                0.5,
            )
        };
        assert!(draw(0.0).pixels.iter().all(|p| *p == material));
        let (half, full) = (draw(0.5), draw(1.0));
        assert!(full[(0, 0)].r().abs_diff(material.r()) <= 1, "only material and a trace of shadow");
        // The drop shadow outside goes on in the notch: strongest next to the arc, below the panel.
        let below = full[(3, 77)];
        assert!(below.a() > material.a() && below.r() < material.r(), "no shadow in the corner: {below:?}");
        assert!(full[(3, 2)].a() < below.a(), "the shadow falls downwards");
        let alpha = [draw(0.0), half, full].map(|t| t[(60, 40)].a());
        assert!(alpha[0] < alpha[1] && alpha[1] < alpha[2] && alpha[2] < 200, "{alpha:?}");
    }

    #[test]
    fn a_resting_plate_is_exactly_the_flat_stock_frame() {
        use crate::{settings::Accent, ui::theme};
        for dark in [true, false] {
            let p = theme::palette(dark, true, Accent::Violet, false);
            let material = p.base.blend(p.card);
            let source = ColorImage::filled([73, 37], material);
            for fill in [p.surface, p.surface_hover, p.selection] {
                let tile = body(0.0, dark).render(&source, 1.0, Some(Finish { fill, edge: p.border }));
                for (x, y) in [(36, 18), (18, 10), (54, 26), (8, 18), (36, 6)] {
                    assert_eq!(material.blend(tile[(x, y)]), material.blend(fill), "{dark} at {x}, {y}");
                }
                assert_eq!(material.blend(tile[(36, 4)]), material.blend(fill.blend(p.border)), "hairline");
            }
        }
    }

    #[test]
    fn labels_stay_readable_on_a_held_plate_over_the_brightest_measured_backdrop() {
        use crate::{settings::Accent, ui::theme};
        for dark in [true, false] {
            let p = theme::palette(dark, true, Accent::Violet, false);
            let expanded = p.surface_hover.gamma_multiply(0.75);
            for (name, ink, layers) in [
                ("button on a card", p.text, vec![p.base, p.card]),
                ("button in the details of an app", p.text, vec![p.base, expanded, p.surface]),
                (
                    "another segment",
                    crate::ui::widgets::segment_ink(&p, 1, 0, 0.0, 1.0),
                    vec![p.base, p.card, crate::ui::widgets::group_fill(&p, p.surface, true)],
                ),
            ] {
                let material = layers.iter().fold(Color32::TRANSPARENT, |b, l| b.blend(*l));
                let source = ColorImage::filled([113, 37], material);
                let lens = Lens { rect: Rect::from_min_size(pos2(4.0, 4.0), vec2(105.0, 29.0)), ..body(1.0, dark) };
                let tile = lens.render(&source, 1.0, Some(Finish { fill: p.surface_hover, edge: p.border }));
                // The whole line of text, from its ascenders to its descenders, up to the plate's padding.
                let label = (12..26).flat_map(|y| (12..101).map(move |x| (x, y)));
                let ground = |at| worst_acrylic(dark).blend(material).blend(tile[at]);
                let ratio = |at| {
                    let (ink, under) = (luminance(ink), luminance(ground(at)));
                    (ink.max(under) + 0.05) / (ink.min(under) + 0.05)
                };
                let worst = label.map(ratio).fold(f32::MAX, f32::min);
                println!("held, dark={dark}: {name} at least {worst:.2}");
                assert!(worst >= 4.5, "dark={dark}: {name} {worst:.2}");
            }
        }
    }

    #[test]
    fn a_held_plate_has_the_thumb_depth_without_a_white_rim_or_any_hue() {
        for dark in [true, false] {
            let p = crate::ui::theme::palette(dark, true, Default::default(), false);
            let material = Color32::from_rgb(103, 103, 103);
            let source = ColorImage::filled([73, 37], material);
            let finish = Finish { fill: p.surface_hover, edge: p.border };
            let tile = body(1.0, dark).render(&source, 1.0, Some(finish));
            let at = |x, y| material.blend(tile[(x, y)]);
            let middle = i16::from(at(36, 18).r());
            assert_eq!(at(36, 18), material.blend(held_fill(dark)));
            assert!(at(12, 8).r() > at(60, 28).r(), "lit from the upper left");
            for (i, px) in tile.pixels.iter().enumerate() {
                let seen = material.blend(*px);
                assert!(seen.r() == seen.g() && seen.g() == seen.b(), "hue at {i}: {seen:?}");
                assert!(i16::from(seen.r()) - middle <= 13, "bright rim at {i}: {seen:?}");
            }
        }
    }

    #[test]
    fn small_buttons_compact_icons_and_short_popups_do_not_fold() {
        for (w, h, panel) in [
            (54.0, 19.0, false),
            (47.0, 19.0, false),
            (44.0, 16.0, false),
            (28.0, 28.0, false),
            (35.0, 35.0, false),
            (40.0, 40.0, false),
            (65.0, 29.0, false),
            (260.0, 24.0, false),
            (80.0, 42.0, true),
            (176.0, 76.0, true),
            (332.0, 144.0, true),
        ] {
            let lens = Lens { rect: Rect::from_min_size(Pos2::ZERO, vec2(w, h)), panel, ..body(1.0, true) };
            let map = |p: Pos2| p + lens.ray(p).0;
            for x in 0..w as i32 {
                for y in 0..h as i32 {
                    let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
                    let dx = map(p + vec2(0.05, 0.0)) - map(p);
                    let dy = map(p + vec2(0.0, 0.05)) - map(p);
                    assert!(dx.x * dy.y > dx.y * dy.x, "fold {w}x{h} at {p:?}");
                }
            }
        }
    }

    fn body(lift: f32, dark: bool) -> Lens {
        Lens { rect: Rect::from_min_size(pos2(4.0, 4.0), vec2(65.0, 29.0)), radius: 10.0, lift, panel: false, dark }
    }

    #[test]
    fn approved_peaks_and_inward_bend_extend_through_the_whole_body() {
        for (lift, expected) in [(0.0, 2.685), (1.0, 3.515)] {
            let lens = body(lift, true);
            let mut peak = 0.0_f32;
            let mut count = 0;
            let mut bent = 0;
            for y in 0..174 {
                for x in 0..390 {
                    let p = lens.rect.min + (vec2(x as f32, y as f32) + Vec2::splat(0.5)) / 6.0;
                    let q = (p - lens.rect.center()).abs() - lens.rect.size() * 0.5 + Vec2::splat(lens.radius);
                    if q.max(Vec2::ZERO).length() >= lens.radius - 0.35 {
                        continue;
                    }
                    let (shift, normal) = lens.ray(p);
                    assert!(shift.dot(p - lens.rect.center()) <= 0.0);
                    assert!(normal.length_sq() < 1.0 && lens.rect.contains(p + shift));
                    peak = peak.max(shift.length());
                    count += 1;
                    bent += usize::from(shift.length() > 0.25);
                }
            }
            println!("lift {lift} peak {peak:.4} pt, {bent}/{count} samples above 0.25 pt");
            assert!((peak - expected).abs() < 0.045, "lift {lift} peak {peak}");
            assert!(100 * bent > 97 * count, "lift {lift} {bent}/{count}");
            assert_eq!(lens.ray(lens.rect.center()).0, Vec2::ZERO);
        }
    }

    #[test]
    fn bent_flat_material_is_exactly_itself_including_alpha() {
        for dark in [false, true] {
            for background in [Color32::from_rgb(103, 117, 137), Color32::from_rgba_premultiplied(20, 20, 22, 105)] {
                let tile = ColorImage::filled([73, 37], background);
                for lift in [0.0, 0.4, 1.0] {
                    let raw = body(lift, dark).render(&tile, 1.0, None);
                    assert!(raw.pixels.iter().all(|&p| background.blend(p) == background));
                }
            }
        }
    }

    #[test]
    fn displaced_pixels_follow_the_actual_source_on_both_axes_and_stay_inside() {
        let mut tile = ColorImage::filled([146, 74], Color32::from_gray(40));
        for y in 0..74 {
            for x in 0..146 {
                tile[(x, y)] = Color32::from_rgb(x as u8, (y * 3) as u8, 101);
            }
        }
        let lens = body(1.0, true);
        let data = lens.render(&tile, 2.0, None);
        for (x, y) in [(38, 36), (108, 36), (72, 20), (72, 56)] {
            let pixel = tile[(x, y)].blend(data[(x, y)]);
            let offset = lens.ray(pos2((x as f32 + 0.5) / 2.0, (y as f32 + 0.5) / 2.0)).0;
            assert!((pixel.r() as f32 - x as f32 - offset.x * 2.0).abs() <= 0.51);
            assert!((pixel.g() as f32 - y as f32 * 3.0 - offset.y * 6.0).abs() <= 0.51);
            assert_ne!(pixel, tile[(x, y)]);
            assert_eq!(pixel.b(), 101);
        }
        assert_eq!(data[(10, 9)], Color32::TRANSPARENT);
    }

    #[test]
    fn a_popup_softens_the_ink_behind_it_far_past_its_own_width() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(228.0, 160.0));
        let panel = Panel { rect: area.shrink(24.0), radius: 12.0, dark: true, opacity: 1.0 };
        let mut source = ColorImage::filled([114, 80], Color32::from_gray(24));
        let flat = panel.render([180, 112], &Panel::soften(source.clone(), 0.5), area, 0.5);
        for y in 0..80 {
            source[(57, y)] = Color32::WHITE;
        }
        let tile = panel.render([180, 112], &Panel::soften(source, 0.5), area, 0.5);
        let rise = |x| i16::from(tile[(x, 56)].r()) - i16::from(flat[(x, 56)].r());
        assert!((4..=16).contains(&rise(90)), "centre {}", rise(90));
        assert!(rise(80) > 0 && rise(100) > 0 && rise(130) == 0);
        assert!((0..179).all(|x| (rise(x) - rise(x + 1)).abs() <= 2), "no visible edge survives");
    }
}

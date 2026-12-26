use crate::core::image as raster;
use crate::core::{Rectangle, Size};
use crate::graphics;

use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::collections::hash_map;

#[derive(Debug)]
pub struct Pipeline {
    cache: RefCell<Cache>,
    col_lut: RefCell<Vec<(usize, usize, u32)>>,
}

impl Pipeline {
    pub fn new() -> Self {
        Self {
            cache: RefCell::new(Cache::default()),
            col_lut: RefCell::new(Vec::new()),
        }
    }

    pub fn dimensions(&self, handle: &raster::Handle) -> Size<u32> {
        if let Some(entry) = self.cache.borrow_mut().allocate(handle) {
            Size::new(entry.width, entry.height)
        } else {
            Size::new(0, 0)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        handle: &raster::Handle,
        filter_method: raster::FilterMethod,
        bounds: Rectangle,
        physical_bounds: Rectangle,
        clip_bounds: Rectangle,
        opacity: f32,
        rotation_radians: f32,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        transform: tiny_skia::Transform,
        clip_mask: Option<&tiny_skia::Mask>,
    ) {
        let mut cache = self.cache.borrow_mut();
        let Some(entry) = cache.allocate(handle) else {
            return;
        };

        let opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if opacity <= 0.0 {
            return;
        }

        // 轴对齐图像直接按脏区 clip_bounds 裁剪光栅化，避免整窗 draw_pixmap 全图采样与混合
        if rotation_radians.abs() < 1e-4
            && physical_bounds.width > 0.0
            && physical_bounds.height > 0.0
        {
            let mut col_lut = self.col_lut.borrow_mut();
            blit_clipped(
                entry,
                physical_bounds,
                clip_bounds,
                filter_method,
                opacity,
                pixels,
                clip_mask,
                &mut col_lut,
            );
            return;
        }

        let image = entry.as_pixmap();
        let width_scale = bounds.width / entry.width as f32;
        let height_scale = bounds.height / entry.height as f32;

        let transform = transform.pre_scale(width_scale, height_scale);

        let quality = match filter_method {
            raster::FilterMethod::Linear => tiny_skia::FilterQuality::Bilinear,
            raster::FilterMethod::Nearest => tiny_skia::FilterQuality::Nearest,
        };

        pixels.draw_pixmap(
            (bounds.x / width_scale) as i32,
            (bounds.y / height_scale) as i32,
            image,
            &tiny_skia::PixmapPaint {
                quality,
                opacity,
                ..Default::default()
            },
            transform,
            clip_mask,
        );
    }

    pub fn trim_cache(&mut self) {
        self.cache.borrow_mut().trim();
    }
}

#[inline]
fn div_255(v: u32) -> u32 {
    (v + 1 + (v >> 8)) >> 8
}

/// 轴对齐脏区裁剪拷贝：仅遍历 physical_bounds ∩ clip_bounds ∩ target 的整数矩形，并严格遵守 clip_mask
#[allow(clippy::too_many_arguments)]
fn blit_clipped(
    src: &Entry,
    physical_bounds: Rectangle,
    clip_bounds: Rectangle,
    filter_method: raster::FilterMethod,
    opacity: f32,
    pixels: &mut tiny_skia::PixmapMut<'_>,
    clip_mask: Option<&tiny_skia::Mask>,
    col_lut: &mut Vec<(usize, usize, u32)>,
) {
    let dst_w = pixels.width() as usize;
    let dst_h = pixels.height() as usize;
    let src_w = src.width as usize;
    let src_h = src.height as usize;
    if dst_w == 0 || dst_h == 0 || src_w == 0 || src_h == 0 {
        return;
    }

    let mask_data = clip_mask
        .filter(|m| m.width() as usize == dst_w && m.height() as usize == dst_h)
        .map(|m| m.data());

    let dx0 = physical_bounds.x.max(clip_bounds.x).max(0.0).floor() as usize;
    let dy0 = physical_bounds.y.max(clip_bounds.y).max(0.0).floor() as usize;
    let dx1 = (physical_bounds.x + physical_bounds.width)
        .min(clip_bounds.x + clip_bounds.width)
        .min(dst_w as f32)
        .ceil()
        .max(0.0) as usize;
    let dy1 = (physical_bounds.y + physical_bounds.height)
        .min(clip_bounds.y + clip_bounds.height)
        .min(dst_h as f32)
        .ceil()
        .max(0.0) as usize;
    if dx0 >= dx1 || dy0 >= dy1 {
        return;
    }

    let op_u32 = (opacity * 256.0).round().clamp(0.0, 256.0) as u32;
    let full_opaque = src.is_opaque && op_u32 == 256;
    let op_255 = (opacity * 255.0).round().clamp(0.0, 255.0) as u32;

    let scale_x = src_w as f32 / physical_bounds.width;
    let scale_y = src_h as f32 / physical_bounds.height;
    let is_1to1 = (physical_bounds.width - src_w as f32).abs() < 1e-3
        && (physical_bounds.height - src_h as f32).abs() < 1e-3
        && (physical_bounds.x - physical_bounds.x.round()).abs() < 1e-3
        && (physical_bounds.y - physical_bounds.y.round()).abs() < 1e-3;
    let use_nearest =
        matches!(filter_method, raster::FilterMethod::Nearest) || is_1to1;

    let src_bytes: &[u8] = bytemuck::cast_slice(&src.pixels);
    let dst_bytes: &mut [u8] = pixels.data_mut();
    let max_sx = (src_w - 1) as f32;
    let max_sy = (src_h - 1) as f32;
    let span_w = dx1 - dx0;

    if use_nearest {
        col_lut.clear();
        col_lut.reserve(span_w);
        for dx in dx0..dx1 {
            let sx = ((dx as f32 + 0.5 - physical_bounds.x) * scale_x - 0.5)
                .round()
                .clamp(0.0, max_sx) as usize;
            col_lut.push((sx, sx, 0));
        }

        for dy in dy0..dy1 {
            let sy = ((dy as f32 + 0.5 - physical_bounds.y) * scale_y - 0.5)
                .round()
                .clamp(0.0, max_sy) as usize;
            let src_row = sy * src_w * 4;
            let dst_row = dy * dst_w * 4;
            if let Some(mask) = mask_data {
                let mask_row = &mask[dy * dst_w..(dy + 1) * dst_w];
                for (i, &(sx, _, _)) in col_lut.iter().enumerate() {
                    let dx = dx0 + i;
                    let ma = mask_row[dx];
                    if ma == 0 {
                        continue;
                    }
                    let si = src_row + sx * 4;
                    let di = dst_row + dx * 4;
                    if ma == 255 {
                        if full_opaque {
                            dst_bytes[di..di + 4]
                                .copy_from_slice(&src_bytes[si..si + 4]);
                        } else {
                            blend_over_pixel(
                                &mut dst_bytes[di..di + 4],
                                [
                                    src_bytes[si],
                                    src_bytes[si + 1],
                                    src_bytes[si + 2],
                                    src_bytes[si + 3],
                                ],
                                op_255,
                            );
                        }
                    } else {
                        blend_over_pixel(
                            &mut dst_bytes[di..di + 4],
                            [
                                src_bytes[si],
                                src_bytes[si + 1],
                                src_bytes[si + 2],
                                src_bytes[si + 3],
                            ],
                            div_255(op_255 * ma as u32),
                        );
                    }
                }
            } else if full_opaque {
                for (i, &(sx, _, _)) in col_lut.iter().enumerate() {
                    let si = src_row + sx * 4;
                    let di = dst_row + (dx0 + i) * 4;
                    dst_bytes[di..di + 4].copy_from_slice(&src_bytes[si..si + 4]);
                }
            } else {
                for (i, &(sx, _, _)) in col_lut.iter().enumerate() {
                    let si = src_row + sx * 4;
                    let di = dst_row + (dx0 + i) * 4;
                    blend_over_pixel(
                        &mut dst_bytes[di..di + 4],
                        [
                            src_bytes[si],
                            src_bytes[si + 1],
                            src_bytes[si + 2],
                            src_bytes[si + 3],
                        ],
                        op_255,
                    );
                }
            }
        }
        return;
    }

    col_lut.clear();
    col_lut.reserve(span_w);
    for dx in dx0..dx1 {
        let sx = ((dx as f32 + 0.5 - physical_bounds.x) * scale_x - 0.5)
            .clamp(0.0, max_sx);
        let x0 = sx.floor() as usize;
        let x1 = (x0 + 1).min(src_w - 1);
        let fx = ((sx - x0 as f32) * 256.0).round() as u32;
        col_lut.push((x0 * 4, x1 * 4, fx));
    }

    for dy in dy0..dy1 {
        let sy = ((dy as f32 + 0.5 - physical_bounds.y) * scale_y - 0.5)
            .clamp(0.0, max_sy);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(src_h - 1);
        let fy = ((sy - y0 as f32) * 256.0).round() as u32;
        let ify = 256 - fy;
        let r0 = y0 * src_w * 4;
        let r1 = y1 * src_w * 4;
        let dst_row = dy * dst_w * 4;
        let mask_row = mask_data.map(|m| &m[dy * dst_w..(dy + 1) * dst_w]);

        for (i, &(ox0, ox1, fx)) in col_lut.iter().enumerate() {
            let dx = dx0 + i;
            let ma = if let Some(mrow) = mask_row {
                let m = mrow[dx];
                if m == 0 {
                    continue;
                }
                m
            } else {
                255
            };

            let ifx = 256 - fx;
            let p00 = r0 + ox0;
            let p10 = r0 + ox1;
            let p01 = r1 + ox0;
            let p11 = r1 + ox1;

            let b = bilerp_ch(src_bytes[p00], src_bytes[p10], src_bytes[p01], src_bytes[p11], fx, ifx, fy, ify);
            let g = bilerp_ch(src_bytes[p00 + 1], src_bytes[p10 + 1], src_bytes[p01 + 1], src_bytes[p11 + 1], fx, ifx, fy, ify);
            let r = bilerp_ch(src_bytes[p00 + 2], src_bytes[p10 + 2], src_bytes[p01 + 2], src_bytes[p11 + 2], fx, ifx, fy, ify);

            let di = dst_row + dx * 4;
            if ma == 255 && full_opaque {
                dst_bytes[di] = b;
                dst_bytes[di + 1] = g;
                dst_bytes[di + 2] = r;
                dst_bytes[di + 3] = 255;
            } else {
                let a = bilerp_ch(src_bytes[p00 + 3], src_bytes[p10 + 3], src_bytes[p01 + 3], src_bytes[p11 + 3], fx, ifx, fy, ify);
                let eff_op = if ma == 255 {
                    op_255
                } else {
                    div_255(op_255 * ma as u32)
                };
                blend_over_pixel(&mut dst_bytes[di..di + 4], [b, g, r, a], eff_op);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn bilerp_ch(
    c00: u8,
    c10: u8,
    c01: u8,
    c11: u8,
    fx: u32,
    ifx: u32,
    fy: u32,
    ify: u32,
) -> u8 {
    let top = c00 as u32 * ifx + c10 as u32 * fx;
    let bot = c01 as u32 * ifx + c11 as u32 * fx;
    ((top * ify + bot * fy + 32_768) >> 16) as u8
}

#[inline]
fn blend_over_pixel(dst: &mut [u8], src: [u8; 4], op_255: u32) {
    let (sb, sg, sr, sa) = if op_255 == 255 {
        (src[0] as u32, src[1] as u32, src[2] as u32, src[3] as u32)
    } else {
        (
            div_255(src[0] as u32 * op_255),
            div_255(src[1] as u32 * op_255),
            div_255(src[2] as u32 * op_255),
            div_255(src[3] as u32 * op_255),
        )
    };
    if sa == 0 {
        return;
    }
    if sa == 255 {
        dst[0] = sb as u8;
        dst[1] = sg as u8;
        dst[2] = sr as u8;
        dst[3] = 255;
        return;
    }
    let inv_a = 255 - sa;
    dst[0] = (sb + div_255(dst[0] as u32 * inv_a)).min(255) as u8;
    dst[1] = (sg + div_255(dst[1] as u32 * inv_a)).min(255) as u8;
    dst[2] = (sr + div_255(dst[2] as u32 * inv_a)).min(255) as u8;
    dst[3] = (sa + div_255(dst[3] as u32 * inv_a)).min(255) as u8;
}

#[derive(Debug, Default)]
struct Cache {
    entries: FxHashMap<raster::Id, Option<Entry>>,
    hits: FxHashSet<raster::Id>,
}

impl Cache {
    pub fn allocate(&mut self, handle: &raster::Handle) -> Option<&Entry> {
        let id = handle.id();

        if let hash_map::Entry::Vacant(entry) = self.entries.entry(id) {
            let image = graphics::image::load(handle).ok()?;

            let mut buffer =
                vec![0u32; image.width() as usize * image.height() as usize];
            let mut is_opaque = true;

            for (i, pixel) in image.pixels().enumerate() {
                let [r, g, b, a] = pixel.0;
                if a != 255 {
                    is_opaque = false;
                }

                buffer[i] = bytemuck::cast(
                    tiny_skia::ColorU8::from_rgba(b, g, r, a).premultiply(),
                );
            }

            let _ = entry.insert(Some(Entry {
                width: image.width(),
                height: image.height(),
                pixels: buffer,
                is_opaque,
            }));
        }

        let _ = self.hits.insert(id);
        self.entries.get(&id).unwrap().as_ref()
    }

    fn trim(&mut self) {
        self.entries.retain(|key, _| self.hits.contains(key));
        self.hits.clear();
    }
}

#[derive(Debug)]
struct Entry {
    width: u32,
    height: u32,
    pixels: Vec<u32>,
    is_opaque: bool,
}

impl Entry {
    fn as_pixmap(&self) -> tiny_skia::PixmapRef<'_> {
        tiny_skia::PixmapRef::from_bytes(
            bytemuck::cast_slice(&self.pixels),
            self.width,
            self.height,
        )
        .expect("Build pixmap from image bytes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(w: u32, h: u32, rgba: [u8; 4]) -> Entry {
        let [r, g, b, a] = rgba;
        let px: u32 = bytemuck::cast(
            tiny_skia::ColorU8::from_rgba(b, g, r, a).premultiply(),
        );
        Entry {
            width: w,
            height: h,
            pixels: vec![px; (w * h) as usize],
            is_opaque: a == 255,
        }
    }

    #[test]
    fn blit_clipped_only_modifies_dirty_rect_for_opaque_image() {
        let src = make_entry(4, 4, [200, 100, 50, 255]);
        let mut dst = tiny_skia::Pixmap::new(10, 10).unwrap();
        let mut dst_mut = dst.as_mut();
        dst_mut.data_mut().fill(17);
        let mut lut = Vec::new();

        blit_clipped(
            &src,
            Rectangle::new(iced_graphics::core::Point::ORIGIN, Size::new(10.0, 10.0)),
            Rectangle::new(
                iced_graphics::core::Point::new(2.0, 3.0),
                Size::new(3.0, 2.0),
            ),
            raster::FilterMethod::Linear,
            1.0,
            &mut dst_mut,
            None,
            &mut lut,
        );

        let data = dst.data();
        for y in 0..10usize {
            for x in 0..10usize {
                let i = (y * 10 + x) * 4;
                if (2..5).contains(&x) && (3..5).contains(&y) {
                    assert_eq!(&data[i..i + 4], &[50, 100, 200, 255]);
                } else {
                    assert_eq!(&data[i..i + 4], &[17, 17, 17, 17]);
                }
            }
        }
    }

    #[test]
    fn blit_clipped_blends_with_opacity_and_clamps_out_of_bounds() {
        let src = make_entry(2, 2, [255, 0, 0, 255]);
        let mut dst = tiny_skia::Pixmap::new(4, 4).unwrap();
        let mut dst_mut = dst.as_mut();
        for px in dst_mut.data_mut().chunks_exact_mut(4) {
            px.copy_from_slice(&[255, 0, 0, 255]); // 蓝色不透明背景（BGRA）
        }
        let mut lut = Vec::new();

        blit_clipped(
            &src,
            Rectangle::new(
                iced_graphics::core::Point::new(-2.0, -2.0),
                Size::new(10.0, 10.0),
            ),
            Rectangle::new(
                iced_graphics::core::Point::new(0.0, 0.0),
                Size::new(2.0, 2.0),
            ),
            raster::FilterMethod::Nearest,
            0.5,
            &mut dst_mut,
            None,
            &mut lut,
        );

        let p0 = &dst.data()[0..4];
        assert_eq!(p0[3], 255);
        assert!((126..=129).contains(&p0[0]));
        assert!((126..=129).contains(&p0[2]));
        assert_eq!(p0[1], 0);
        // 脏区外像素未被改动
        assert_eq!(&dst.data()[(3 * 4 + 3) * 4..], &[255, 0, 0, 255]);
    }

    #[test]
    fn blit_clipped_strictly_respects_clip_mask_on_fractional_bounds() {
        let src = make_entry(4, 4, [240, 200, 120, 255]);
        let frac_clip = Rectangle::new(
            iced_graphics::core::Point::new(2.75, 3.75),
            Size::new(4.5, 4.5),
        );
        let mut mask = tiny_skia::Mask::new(10, 10).unwrap();
        crate::engine::adjust_clip_mask(&mut mask, frac_clip);
        let mask_bytes = mask.data().to_vec();

        for method in [raster::FilterMethod::Linear, raster::FilterMethod::Nearest] {
            let mut dst = tiny_skia::Pixmap::new(10, 10).unwrap();
            let mut dst_mut = dst.as_mut();
            let sentinel = [17u8, 29, 43, 255];
            for px in dst_mut.data_mut().chunks_exact_mut(4) {
                px.copy_from_slice(&sentinel);
            }
            let mut lut = Vec::new();

            blit_clipped(
                &src,
                Rectangle::new(
                    iced_graphics::core::Point::ORIGIN,
                    Size::new(10.0, 10.0),
                ),
                frac_clip,
                method,
                1.0,
                &mut dst_mut,
                Some(&mask),
                &mut lut,
            );

            let data = dst.data();
            for y in 0..10usize {
                for x in 0..10usize {
                    let idx = y * 10 + x;
                    let i = idx * 4;
                    if mask_bytes[idx] == 0 {
                        assert_eq!(
                            &data[i..i + 4],
                            &sentinel,
                            "method={method:?} 遮罩外像素 ({x}, {y}) 不得被 blit_clipped 改写"
                        );
                    } else if mask_bytes[idx] == 255 {
                        assert_eq!(
                            &data[i..i + 4],
                            &[120, 200, 240, 255],
                            "method={method:?} 遮罩内像素 ({x}, {y}) 应写入源像素"
                        );
                    }
                }
            }
        }
    }
}

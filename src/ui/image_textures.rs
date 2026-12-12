//! The textures a terminal draws its Kitty images from, kept in step with the session's mirror of those images.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use egui::{ColorImage, Rect, TextureHandle, TextureId, TextureOptions, pos2, vec2};
use felis_client_core::{ClientImage, ImageDraw, ImageShadow};
use felis_protocol::ImageId;
use felis_protocol::messages::ImageFormat;

/// Scaled images are smoothed, unlike the glyph atlases, which are drawn at their own size.
const OPTIONS: TextureOptions = TextureOptions::LINEAR;

struct Uploaded {
    texture: TextureHandle,
    generation: u64,
}

/// One texture per image a placement names.
pub struct ImageTextures {
    egui: egui::Context,
    max_side: u32,
    uploaded: HashMap<ImageId, Uploaded>,
}

impl ImageTextures {
    /// `max_side` is the largest texture side the GPU accepts, in pixels.
    pub fn new(egui: egui::Context, max_side: u32) -> Self {
        Self {
            egui,
            max_side,
            uploaded: HashMap::new(),
        }
    }

    /// Uploads each of `live` whose pixels changed since its last upload, and frees the textures of every other image.
    pub fn sync(&mut self, images: &ImageShadow, live: &[ImageId]) {
        self.uploaded
            .retain(|id, _| live.contains(id) && images.image(*id).is_some());
        for &id in live {
            let Some(image) = images.image(id) else {
                continue;
            };
            if self
                .uploaded
                .get(&id)
                .is_some_and(|uploaded| uploaded.generation == image.generation())
            {
                continue;
            }
            let Some(pixels) = self.pixels(image) else {
                continue;
            };
            let generation = image.generation();
            match self.uploaded.entry(id) {
                Entry::Occupied(mut entry) => {
                    let uploaded = entry.get_mut();
                    uploaded.texture.set(pixels, OPTIONS);
                    uploaded.generation = generation;
                }
                Entry::Vacant(entry) => {
                    let texture =
                        self.egui
                            .load_texture(format!("kitty image {id}"), pixels, OPTIONS);
                    entry.insert(Uploaded {
                        texture,
                        generation,
                    });
                }
            }
        }
    }

    /// The displayed frame of `image`, or `None` when it cannot be uploaded now.
    fn pixels(&self, image: &ClientImage) -> Option<ColorImage> {
        // A frame still arriving keeps the last upload on screen, as kitty keeps showing the frame it had.
        if !image.is_drawable() || !image.is_complete() {
            return None;
        }
        // Downscaling to fit would need its own resampling pass, which no image a terminal shows has called for yet.
        if image.width > self.max_side || image.height > self.max_side {
            return None;
        }
        let size = [image.width as usize, image.height as usize];
        let bytes = image.pixels();
        let bytes_per_pixel = match image.format {
            ImageFormat::Rgba32 => 4,
            ImageFormat::Rgb24 => 3,
        };
        if bytes.len() != size[0] * size[1] * bytes_per_pixel {
            return None;
        }
        Some(match image.format {
            ImageFormat::Rgba32 => ColorImage::from_rgba_unmultiplied(size, bytes),
            ImageFormat::Rgb24 => ColorImage::from_rgb(size, bytes),
        })
    }

    /// The texture `draw` samples, or `None` when the upload is missing or of another size than the layout assumed.
    pub fn texture(&self, draw: &ImageDraw) -> Option<TextureId> {
        let size = draw.image_size.map(|side| side as usize);
        self.uploaded
            .get(&draw.image_id)
            .filter(|uploaded| uploaded.texture.resolution() == size)
            .map(|uploaded| uploaded.texture.id())
    }
}

/// The part of the texture `draw` samples, in egui's 0 to 1 texture coordinates.
pub fn source_uv(draw: &ImageDraw) -> Rect {
    let [width, height] = draw.image_size.map(|side| side.max(1) as f32);
    let [x, y, w, h] = draw.src;
    Rect::from_min_size(pos2(x / width, y / height), vec2(w / width, h / height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(image_size: [u32; 2], src: [f32; 4]) -> ImageDraw {
        ImageDraw {
            image_id: ImageId(1),
            image_size,
            src,
            dst: [0.0, 0.0, 10.0, 10.0],
        }
    }

    #[test]
    fn a_whole_image_samples_the_whole_texture() {
        let uv = source_uv(&draw([40, 20], [0.0, 0.0, 40.0, 20.0]));
        assert_eq!(uv, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
    }

    #[test]
    fn a_cropped_source_samples_its_share_of_the_texture() {
        let uv = source_uv(&draw([40, 20], [10.0, 5.0, 20.0, 10.0]));
        assert_eq!(uv, Rect::from_min_max(pos2(0.25, 0.25), pos2(0.75, 0.75)));
    }
}

//! Dependency-free image and audio foundation for `std.media`.
//!
//! Images are RGBA8 buffers with PPM (P6/P3) and BMP (24/32-bit BI_RGB)
//! codecs. Audio is 16-bit PCM WAV. Everything is pure data so the same code
//! runs on every host target without platform libraries.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageData {
    pub width: usize,
    pub height: usize,
    /// Row-major RGBA bytes, four per pixel.
    pub pixels: Vec<u8>,
}

fn checked_rgba_len(width: usize, height: usize) -> Result<usize, String> {
    if width == 0 || height == 0 {
        return Err("image width and height must be positive".into());
    }
    width
        .checked_mul(height)
        .and_then(|count| count.checked_mul(4))
        .ok_or_else(|| "image dimensions are too large".to_string())
}

impl ImageData {
    pub fn new(width: usize, height: usize) -> Result<ImageData, String> {
        let len = checked_rgba_len(width, height)?;
        Ok(ImageData {
            width,
            height,
            pixels: vec![0; len],
        })
    }

    pub fn from_rgba(width: usize, height: usize, pixels: &[u8]) -> Result<ImageData, String> {
        let len = checked_rgba_len(width, height)?;
        if pixels.len() != len {
            return Err(format!(
                "RGBA pixel data has {} bytes but a {width}x{height} image needs {len}",
                pixels.len()
            ));
        }
        Ok(ImageData {
            width,
            height,
            pixels: pixels.to_vec(),
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    fn offset(&self, x: usize, y: usize) -> usize {
        (y * self.width + x) * 4
    }

    pub fn get_pixel(&self, x: i64, y: i64) -> Option<(u8, u8, u8, u8)> {
        if x < 0 || y < 0 {
            return None;
        }
        let (x, y) = (x as usize, y as usize);
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = self.offset(x, y);
        Some((
            self.pixels[offset],
            self.pixels[offset + 1],
            self.pixels[offset + 2],
            self.pixels[offset + 3],
        ))
    }

    pub fn set_pixel(&mut self, x: i64, y: i64, r: u8, g: u8, b: u8, a: u8) -> bool {
        if x < 0 || y < 0 {
            return false;
        }
        let (x, y) = (x as usize, y as usize);
        if x >= self.width || y >= self.height {
            return false;
        }
        let offset = self.offset(x, y);
        self.pixels[offset] = r;
        self.pixels[offset + 1] = g;
        self.pixels[offset + 2] = b;
        self.pixels[offset + 3] = a;
        true
    }

    pub fn fill(&mut self, r: u8, g: u8, b: u8, a: u8) {
        for pixel in self.pixels.chunks_exact_mut(4) {
            pixel[0] = r;
            pixel[1] = g;
            pixel[2] = b;
            pixel[3] = a;
        }
    }

    /// Copy `other` onto this image with its top-left corner at `(x, y)`.
    /// Pixels outside the destination are clipped.
    pub fn blit(&mut self, other: &ImageData, x: i64, y: i64) {
        for oy in 0..other.height {
            let dy = y + oy as i64;
            if dy < 0 || dy >= self.height as i64 {
                continue;
            }
            for ox in 0..other.width {
                let dx = x + ox as i64;
                if dx < 0 || dx >= self.width as i64 {
                    continue;
                }
                let src = other.offset(ox, oy);
                let dst = self.offset(dx as usize, dy as usize);
                self.pixels[dst..dst + 4].copy_from_slice(&other.pixels[src..src + 4]);
            }
        }
    }

    pub fn crop(&self, x: i64, y: i64, w: i64, h: i64) -> Result<ImageData, String> {
        if x < 0 || y < 0 || w <= 0 || h <= 0 {
            return Err("crop needs a non-negative origin and a positive size".into());
        }
        let (x, y, w, h) = (x as usize, y as usize, w as usize, h as usize);
        if x + w > self.width || y + h > self.height {
            return Err(format!(
                "crop {w}x{h} at ({x}, {y}) leaves a {}x{} image",
                self.width, self.height
            ));
        }
        let mut out = ImageData::new(w, h)?;
        for row in 0..h {
            let src = self.offset(x, y + row);
            let dst = out.offset(0, row);
            out.pixels[dst..dst + w * 4].copy_from_slice(&self.pixels[src..src + w * 4]);
        }
        Ok(out)
    }

    pub fn flip_horizontal(&mut self) {
        for y in 0..self.height {
            for x in 0..self.width / 2 {
                let left = self.offset(x, y);
                let right = self.offset(self.width - 1 - x, y);
                for channel in 0..4 {
                    self.pixels.swap(left + channel, right + channel);
                }
            }
        }
    }

    pub fn flip_vertical(&mut self) {
        for y in 0..self.height / 2 {
            let top = y * self.width * 4;
            let bottom = (self.height - 1 - y) * self.width * 4;
            let row = self.width * 4;
            for index in 0..row {
                self.pixels.swap(top + index, bottom + index);
            }
        }
    }

    pub fn grayscale(&mut self) {
        for pixel in self.pixels.chunks_exact_mut(4) {
            let luma =
                ((pixel[0] as u32 * 299 + pixel[1] as u32 * 587 + pixel[2] as u32 * 114 + 500)
                    / 1000) as u8;
            pixel[0] = luma;
            pixel[1] = luma;
            pixel[2] = luma;
        }
    }

    pub fn invert(&mut self) {
        for pixel in self.pixels.chunks_exact_mut(4) {
            pixel[0] = 255 - pixel[0];
            pixel[1] = 255 - pixel[1];
            pixel[2] = 255 - pixel[2];
        }
    }

    pub fn to_rgba(&self) -> &[u8] {
        &self.pixels
    }

    /// Binary PPM (`P6`) with 8-bit RGB channels.
    pub fn encode_ppm(&self) -> Vec<u8> {
        let header = format!("P6\n{} {}\n255\n", self.width, self.height);
        let mut out = Vec::with_capacity(header.len() + self.width * self.height * 3);
        out.extend_from_slice(header.as_bytes());
        for pixel in self.pixels.chunks_exact(4) {
            out.extend_from_slice(&pixel[..3]);
        }
        out
    }

    pub fn decode_ppm(bytes: &[u8]) -> Result<ImageData, String> {
        let mut reader = PpmReader { bytes, pos: 0 };
        let magic = reader.token()?;
        let binary = match magic.as_str() {
            "P6" => true,
            "P3" => false,
            other => {
                return Err(format!(
                    "unsupported PPM magic `{other}`; expected P6 or P3"
                ))
            }
        };
        let width = reader.number()? as usize;
        let height = reader.number()? as usize;
        let max_value = reader.number()? as usize;
        if width == 0 || height == 0 {
            return Err("PPM width and height must be positive".into());
        }
        if max_value == 0 || max_value > 255 {
            return Err(format!("PPM max value {max_value} is outside 1..=255"));
        }
        let len = checked_rgba_len(width, height)?;
        let mut image = ImageData::new(width, height)?;
        let scale = |value: usize| -> Result<u8, String> {
            if value > max_value {
                return Err(format!("PPM sample {value} exceeds max value {max_value}"));
            }
            Ok(if max_value == 255 {
                value as u8
            } else {
                ((value * 255 + max_value / 2) / max_value) as u8
            })
        };
        if binary {
            // Exactly one whitespace byte separates the header from binary data.
            let Some(&byte) = bytes.get(reader.pos) else {
                return Err("PPM data is missing after the header".into());
            };
            if !byte.is_ascii_whitespace() {
                return Err("PPM header must be followed by whitespace".into());
            }
            reader.pos += 1;
            if byte == b'\r' && bytes.get(reader.pos) == Some(&b'\n') {
                reader.pos += 1;
            }
            let needed = width * height * 3;
            let data = bytes
                .get(reader.pos..reader.pos + needed)
                .ok_or_else(|| "PPM binary data is truncated".to_string())?;
            for (index, pixel) in image.pixels.chunks_exact_mut(4).enumerate() {
                let base = index * 3;
                pixel[0] = scale(data[base] as usize)?;
                pixel[1] = scale(data[base + 1] as usize)?;
                pixel[2] = scale(data[base + 2] as usize)?;
                pixel[3] = 255;
            }
        } else {
            for pixel in image.pixels.chunks_exact_mut(4) {
                for channel in 0..3 {
                    pixel[channel] = scale(reader.number()?)?;
                }
                pixel[3] = 255;
            }
        }
        debug_assert_eq!(image.pixels.len(), len);
        Ok(image)
    }

    /// 24-bit BI_RGB BMP, bottom-up rows padded to four bytes.
    pub fn encode_bmp(&self) -> Vec<u8> {
        let row = (self.width * 3 + 3) / 4 * 4;
        let pixel_bytes = row * self.height;
        let file_size = 54 + pixel_bytes;
        let mut out = Vec::with_capacity(file_size);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(file_size as u32).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(self.width as i32).to_le_bytes());
        out.extend_from_slice(&(self.height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for y in (0..self.height).rev() {
            let start = out.len();
            for x in 0..self.width {
                let offset = self.offset(x, y);
                out.push(self.pixels[offset + 2]);
                out.push(self.pixels[offset + 1]);
                out.push(self.pixels[offset]);
            }
            out.resize(start + row, 0);
        }
        debug_assert_eq!(out.len(), file_size);
        out
    }

    pub fn decode_bmp(bytes: &[u8]) -> Result<ImageData, String> {
        if bytes.len() < 54 {
            return Err("BMP file is too small".into());
        }
        if &bytes[0..2] != b"BM" {
            return Err("not a BMP file (missing BM signature)".into());
        }
        let u16_at =
            |offset: usize| -> u16 { u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) };
        let u32_at = |offset: usize| -> u32 {
            u32::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ])
        };
        let i32_at = |offset: usize| -> i32 { u32_at(offset) as i32 };
        let data_offset = u32_at(10) as usize;
        let dib_size = u32_at(14) as usize;
        if dib_size < 40 {
            return Err(format!("unsupported BMP header size {dib_size}"));
        }
        let width = i32_at(18);
        let height = i32_at(22);
        let planes = u16_at(26);
        let bits = u16_at(28);
        let compression = u32_at(30);
        if width <= 0 {
            return Err("BMP width must be positive".into());
        }
        if height == 0 {
            return Err("BMP height must not be zero".into());
        }
        if planes != 1 {
            return Err(format!("BMP planes must be 1, found {planes}"));
        }
        if bits != 24 && bits != 32 {
            return Err(format!(
                "unsupported BMP bit depth {bits}; expected 24 or 32"
            ));
        }
        if compression != 0 {
            return Err(format!(
                "unsupported BMP compression {compression}; only BI_RGB is supported"
            ));
        }
        let top_down = height < 0;
        let width = width as usize;
        let height = height.unsigned_abs() as usize;
        let bytes_per_pixel = (bits / 8) as usize;
        let stride = (width * bytes_per_pixel + 3) / 4 * 4;
        let data_len = stride
            .checked_mul(height)
            .ok_or_else(|| "BMP dimensions are too large".to_string())?;
        if data_offset
            .checked_add(data_len)
            .map_or(true, |end| end > bytes.len())
        {
            return Err("BMP pixel data is truncated".into());
        }
        let mut image = ImageData::new(width, height)?;
        for row in 0..height {
            let y = if top_down { row } else { height - 1 - row };
            let src_row = data_offset + row * stride;
            for x in 0..width {
                let src = src_row + x * bytes_per_pixel;
                let dst = image.offset(x, y);
                image.pixels[dst] = bytes[src + 2];
                image.pixels[dst + 1] = bytes[src + 1];
                image.pixels[dst + 2] = bytes[src];
                image.pixels[dst + 3] = if bytes_per_pixel == 4 {
                    bytes[src + 3]
                } else {
                    255
                };
            }
        }
        Ok(image)
    }
}

struct PpmReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PpmReader<'a> {
    fn skip_space(&mut self) {
        loop {
            while self
                .bytes
                .get(self.pos)
                .is_some_and(|byte| byte.is_ascii_whitespace())
            {
                self.pos += 1;
            }
            if self.bytes.get(self.pos) == Some(&b'#') {
                while self.bytes.get(self.pos).is_some_and(|byte| *byte != b'\n') {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn token(&mut self) -> Result<String, String> {
        self.skip_space();
        let start = self.pos;
        while self
            .bytes
            .get(self.pos)
            .is_some_and(|byte| !byte.is_ascii_whitespace() && *byte != b'#')
        {
            self.pos += 1;
        }
        if start == self.pos {
            return Err("unexpected end of PPM header".into());
        }
        String::from_utf8(self.bytes[start..self.pos].to_vec())
            .map_err(|_| "PPM header is not valid text".to_string())
    }

    fn number(&mut self) -> Result<usize, String> {
        let token = self.token()?;
        token
            .parse::<usize>()
            .map_err(|_| format!("invalid PPM number `{token}`"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WavData {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub samples: Vec<i16>,
}

pub fn encode_wav(data: &WavData) -> Result<Vec<u8>, String> {
    if data.bits_per_sample != 16 {
        return Err(format!(
            "WAV encoding supports 16-bit PCM, found {} bits",
            data.bits_per_sample
        ));
    }
    if data.channels == 0 || data.channels > 8 {
        return Err(format!(
            "WAV channels must be between 1 and 8, found {}",
            data.channels
        ));
    }
    if data.sample_rate == 0 {
        return Err("WAV sample rate must be positive".into());
    }
    if data.samples.len() % data.channels as usize != 0 {
        return Err(format!(
            "WAV sample count {} is not a multiple of {} channels",
            data.samples.len(),
            data.channels
        ));
    }
    let data_size = data
        .samples
        .len()
        .checked_mul(2)
        .filter(|size| *size <= u32::MAX as usize - 36)
        .ok_or_else(|| "WAV data is too large".to_string())?;
    let byte_rate = data.sample_rate as u64 * data.channels as u64 * 2;
    if byte_rate > u32::MAX as u64 {
        return Err("WAV byte rate is too large".into());
    }
    let block_align = data.channels * 2;
    let mut out = Vec::with_capacity(44 + data_size);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_size) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&data.channels.to_le_bytes());
    out.extend_from_slice(&data.sample_rate.to_le_bytes());
    out.extend_from_slice(&(byte_rate as u32).to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_size as u32).to_le_bytes());
    for sample in &data.samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    Ok(out)
}

pub fn decode_wav(bytes: &[u8]) -> Result<WavData, String> {
    if bytes.len() < 12 {
        return Err("WAV file is too small".into());
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut pos = 12usize;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<(usize, usize)> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let body = pos + 8;
        let end = body
            .checked_add(size)
            .ok_or_else(|| "WAV chunk size overflows".to_string())?;
        if end > bytes.len() {
            return Err("WAV chunk is truncated".into());
        }
        match id {
            b"fmt " => {
                if size < 16 {
                    return Err("WAV fmt chunk is too small".into());
                }
                let u16_at = |offset: usize| -> u16 {
                    u16::from_le_bytes([bytes[body + offset], bytes[body + offset + 1]])
                };
                let u32_at = |offset: usize| -> u32 {
                    u32::from_le_bytes([
                        bytes[body + offset],
                        bytes[body + offset + 1],
                        bytes[body + offset + 2],
                        bytes[body + offset + 3],
                    ])
                };
                format = Some((u16_at(0), u16_at(2), u32_at(4), u16_at(14)));
            }
            b"data" => {
                data = Some((body, size));
            }
            _ => {}
        }
        pos = end + (size & 1);
    }
    let (audio_format, channels, sample_rate, bits_per_sample) =
        format.ok_or_else(|| "WAV file has no fmt chunk".to_string())?;
    if audio_format != 1 {
        return Err(format!(
            "unsupported WAV audio format {audio_format}; expected PCM (1)"
        ));
    }
    if bits_per_sample != 16 {
        return Err(format!(
            "unsupported WAV bit depth {bits_per_sample}; expected 16"
        ));
    }
    if channels == 0 || channels > 8 {
        return Err(format!(
            "WAV channels must be between 1 and 8, found {channels}"
        ));
    }
    if sample_rate == 0 {
        return Err("WAV sample rate must be positive".into());
    }
    let (body, size) = data.ok_or_else(|| "WAV file has no data chunk".to_string())?;
    let frame = channels as usize * 2;
    if size % frame != 0 {
        return Err(format!(
            "WAV data size {size} is not a multiple of the frame size {frame}"
        ));
    }
    let samples = bytes[body..body + size]
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    Ok(WavData {
        sample_rate,
        channels,
        bits_per_sample,
        samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_image() -> ImageData {
        let mut image = ImageData::new(2, 2).unwrap();
        assert!(image.set_pixel(0, 0, 255, 0, 0, 255));
        assert!(image.set_pixel(1, 0, 0, 255, 0, 128));
        assert!(image.set_pixel(0, 1, 0, 0, 255, 64));
        image
    }

    #[test]
    fn validates_dimensions_and_pixels() {
        assert!(ImageData::new(0, 3).is_err());
        assert!(ImageData::new(3, 0).is_err());
        assert!(ImageData::from_rgba(2, 2, &[0; 15]).is_err());
        let image = ImageData::from_rgba(2, 2, &[0; 16]).unwrap();
        assert_eq!(image.width(), 2);
        assert_eq!(image.height(), 2);
        assert_eq!(image.pixels.len(), 16);
    }

    #[test]
    fn pixel_primitives_and_bounds() {
        let mut image = sample_image();
        assert_eq!(image.get_pixel(0, 0), Some((255, 0, 0, 255)));
        assert_eq!(image.get_pixel(1, 0), Some((0, 255, 0, 128)));
        assert_eq!(image.get_pixel(2, 0), None);
        assert_eq!(image.get_pixel(-1, 0), None);
        assert!(!image.set_pixel(5, 5, 1, 2, 3, 4));
        image.fill(10, 20, 30, 40);
        assert_eq!(image.get_pixel(1, 1), Some((10, 20, 30, 40)));
        image.invert();
        assert_eq!(image.get_pixel(1, 1), Some((245, 235, 225, 40)));
        image.grayscale();
        let (r, g, b, a) = image.get_pixel(0, 0).unwrap();
        assert_eq!(r, g);
        assert_eq!(g, b);
        assert_eq!(a, 40);
    }

    #[test]
    fn blit_clips_and_crop_extracts() {
        let mut canvas = ImageData::from_rgba(3, 3, &[1; 36]).unwrap();
        let patch = sample_image();
        canvas.blit(&patch, 2, -1);
        assert_eq!(canvas.get_pixel(2, 0), Some((0, 0, 255, 64)));
        assert_eq!(canvas.get_pixel(0, 0), Some((1, 1, 1, 1)));
        let cropped = patch.crop(0, 1, 2, 1).unwrap();
        assert_eq!(cropped.width(), 2);
        assert_eq!(cropped.height(), 1);
        assert_eq!(cropped.get_pixel(0, 0), Some((0, 0, 255, 64)));
        assert!(patch.crop(0, 0, 3, 1).is_err());
        assert!(patch.crop(-1, 0, 1, 1).is_err());
    }

    #[test]
    fn flips_are_symmetrical() {
        let original = sample_image();
        let mut image = original.clone();
        image.flip_horizontal();
        assert_eq!(image.get_pixel(1, 0), Some((255, 0, 0, 255)));
        assert_eq!(image.get_pixel(0, 0), Some((0, 255, 0, 128)));
        image.flip_vertical();
        assert_eq!(image.get_pixel(1, 1), Some((255, 0, 0, 255)));
        image.flip_horizontal();
        image.flip_vertical();
        assert_eq!(image, original);
    }

    /// PPM and 24-bit BMP do not store alpha; compare RGB and expect opaque output.
    fn assert_rgb_equal(actual: &ImageData, expected: &ImageData) {
        assert_eq!(
            (actual.width(), actual.height()),
            (expected.width(), expected.height())
        );
        for (a, e) in actual
            .pixels
            .chunks_exact(4)
            .zip(expected.pixels.chunks_exact(4))
        {
            assert_eq!(&a[..3], &e[..3]);
            assert_eq!(a[3], 255);
        }
    }

    #[test]
    fn ppm_roundtrips_binary_and_ascii() {
        let image = sample_image();
        let encoded = image.encode_ppm();
        assert!(encoded.starts_with(b"P6\n2 2\n255\n"));
        assert_rgb_equal(&ImageData::decode_ppm(&encoded).unwrap(), &image);
        let ascii = b"P3\n# comment\n2 1\n255\n255 0 0 0 255 0\n";
        let decoded = ImageData::decode_ppm(ascii).unwrap();
        assert_eq!(decoded.width(), 2);
        assert_eq!(decoded.get_pixel(0, 0), Some((255, 0, 0, 255)));
        assert_eq!(decoded.get_pixel(1, 0), Some((0, 255, 0, 255)));
        assert!(ImageData::decode_ppm(b"P6\n2 2\n255\nabc").is_err());
        assert!(ImageData::decode_ppm(b"P2\n1 1\n255\n0\n").is_err());
        assert!(ImageData::decode_ppm(b"P3\n1 1\n255\n256 0 0\n").is_err());
    }

    #[test]
    fn bmp_roundtrips_with_row_padding() {
        let image = sample_image();
        let encoded = image.encode_bmp();
        assert_eq!(&encoded[0..2], b"BM");
        let file_size = u32::from_le_bytes([encoded[2], encoded[3], encoded[4], encoded[5]]);
        assert_eq!(file_size as usize, encoded.len());
        assert_eq!(encoded.len(), 54 + 16);
        assert_rgb_equal(&ImageData::decode_bmp(&encoded).unwrap(), &image);
        assert!(ImageData::decode_bmp(b"BM short").is_err());
        assert!(ImageData::decode_ppm(b"nope").is_err());
    }

    #[test]
    fn wav_roundtrips_and_rejects_invalid_data() {
        let wav = WavData {
            sample_rate: 8000,
            channels: 1,
            bits_per_sample: 16,
            samples: vec![0, 1, -1, 32767],
        };
        let encoded = encode_wav(&wav).unwrap();
        assert_eq!(&encoded[0..4], b"RIFF");
        assert_eq!(&encoded[8..12], b"WAVE");
        assert_eq!(decode_wav(&encoded).unwrap(), wav);

        let stereo = WavData {
            sample_rate: 44100,
            channels: 2,
            bits_per_sample: 16,
            samples: vec![1, 2, 3, 4],
        };
        let encoded = encode_wav(&stereo).unwrap();
        assert_eq!(decode_wav(&encoded).unwrap(), stereo);

        let bad_bits = WavData {
            bits_per_sample: 8,
            ..wav.clone()
        };
        assert!(encode_wav(&bad_bits).is_err());
        let bad_channel_count = WavData {
            channels: 0,
            samples: Vec::new(),
            ..wav.clone()
        };
        assert!(encode_wav(&bad_channel_count).is_err());
        let odd_samples = WavData {
            channels: 2,
            samples: vec![1, 2, 3],
            ..wav.clone()
        };
        assert!(encode_wav(&odd_samples).is_err());
        assert!(decode_wav(&encoded[..20]).is_err());
        assert!(decode_wav(b"RIFFxxxxWAVE").is_err());
    }

    #[test]
    fn wav_decoder_skips_unknown_chunks() {
        let wav = WavData {
            sample_rate: 16000,
            channels: 1,
            bits_per_sample: 16,
            samples: vec![7, -7],
        };
        let base = encode_wav(&wav).unwrap();
        // Insert a 3-byte unknown chunk (plus padding) after the fmt chunk.
        let mut with_chunk = Vec::new();
        with_chunk.extend_from_slice(&base[..36]);
        with_chunk.extend_from_slice(b"LIST");
        with_chunk.extend_from_slice(&3u32.to_le_bytes());
        with_chunk.extend_from_slice(&[1, 2, 3, 0]);
        with_chunk.extend_from_slice(&base[36..]);
        let riff_size = (with_chunk.len() - 8) as u32;
        with_chunk[4..8].copy_from_slice(&riff_size.to_le_bytes());
        assert_eq!(decode_wav(&with_chunk).unwrap(), wav);
    }
}

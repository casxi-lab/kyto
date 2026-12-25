//! Comparing a region of a captured frame with what a step expects
//! (`docs/bench/formats.md`, comparing a region). A run reads the region in
//! each frame; a receipt holds what it read, and [`Comparison::matches`]
//! judges that alone, so a reader of a receipt judges as the run did.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::digest::Sha256;
use crate::instance::PixelFormat;
use crate::steps::Comparison;

/// The highest brightness of a dark cell.
const DARK: u8 = 85;

/// The lowest brightness of a light cell.
const LIGHT: u8 = 170;

/// The place of a region in a frame, in pixels: `x`, `y`, `width` and
/// `height`.
pub type Area = [u32; 4];

/// The bytes of `area` in a frame `width` pixels wide, row by row from the
/// top left: red, green and blue of each pixel, or its brightness alone in a
/// format that has no colour of its own for each. `None` when the frame is
/// too short to hold the area.
pub fn cut(frame: &[u8], width: u32, format: PixelFormat, area: Area) -> Option<Vec<u8>> {
    let [x, y, columns, rows] = area.map(|side| side as usize);
    // The bytes of a pixel in the frame, and which of them the region has.
    let (size, kept): (usize, &[usize]) = match format {
        PixelFormat::Rgb24 => (3, &[0, 1, 2]),
        PixelFormat::Rgb32 => (4, &[0, 1, 2]),
        PixelFormat::Yuy2 => (2, &[0]),
        PixelFormat::Uyvy => (2, &[1]),
    };
    let mut bytes = Vec::with_capacity(columns * rows * kept.len());
    for row in y..y + rows {
        let start = (row * width as usize + x) * size;
        for pixel in frame.get(start..start + columns * size)?.chunks_exact(size) {
            bytes.extend(kept.iter().map(|at| pixel[*at]));
        }
    }
    Some(bytes)
}

/// What a region read in one frame: the digest of its bytes, and what its
/// method makes of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub sha256: Sha256,
    /// The brightness of each cell, only for a pattern.
    pub brightness: Option<Brightness>,
    /// The pixels that differ from the picture, only for a tolerance.
    pub outliers: Option<u64>,
}

/// The brightness of cells, row by row, written as two lowercase
/// hexadecimal digits each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brightness(pub Vec<u8>);

impl Brightness {
    /// Each cell as a pattern writes it: `0` for dark, `1` for light and `?`
    /// for one that is neither.
    pub fn cells(&self) -> String {
        let cell = |brightness: &u8| match brightness {
            0..=DARK => '0',
            LIGHT.. => '1',
            _ => '?',
        };
        self.0.iter().map(cell).collect()
    }
}

impl Serialize for Brightness {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let digits: String = self.0.iter().map(|byte| format!("{byte:02x}")).collect();
        serializer.serialize_str(&digits)
    }
}

impl<'de> Deserialize<'de> for Brightness {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let lower = |digit: &u8| matches!(digit, b'0'..=b'9' | b'a'..=b'f');
        if text.len() % 2 != 0 || !text.as_bytes().iter().all(lower) {
            return Err(de::Error::custom(
                "not pairs of lowercase hexadecimal digits",
            ));
        }
        let (pairs, _) = text.as_bytes().as_chunks::<2>();
        let byte = |[high, low]: &[u8; 2]| (nibble(*high) << 4) | nibble(*low);
        Ok(Self(pairs.iter().map(byte).collect()))
    }
}

/// The value of a lowercase hexadecimal digit.
fn nibble(digit: u8) -> u8 {
    match digit {
        b'a'..=b'f' => digit - b'a' + 10,
        _ => digit - b'0',
    }
}

impl Comparison {
    /// Reads the `bytes` of a region `width` pixels wide and `height` high,
    /// as [`cut`] gives them. `picture` is that of a tolerance, in the same
    /// form.
    pub fn read(&self, bytes: &[u8], width: u32, height: u32, picture: Option<&[u8]>) -> Reading {
        let size = [width as usize, height as usize];
        let (mut brightness, mut outliers) = (None, None);
        match self {
            Comparison::Exact { .. } => {}
            Comparison::Pattern { columns, rows, .. } => {
                let cells = [*columns as usize, *rows as usize];
                brightness = Some(Brightness(cell_brightness(bytes, size, cells)));
            }
            Comparison::Tolerance {
                max_channel_difference,
                ..
            } => {
                let picture = picture.unwrap_or_default();
                let far = |(one, other): (&u8, &u8)| one.abs_diff(*other) > *max_channel_difference;
                let (pixels, _) = bytes.as_chunks::<3>();
                let (expected, _) = picture.as_chunks::<3>();
                let differ = pixels
                    .iter()
                    .zip(expected)
                    .filter(|(one, other)| one.iter().zip(*other).any(far));
                outliers = Some(differ.count() as u64);
            }
        }
        Reading {
            sha256: Sha256::of(bytes),
            brightness,
            outliers,
        }
    }

    /// Whether a region of `pixels` pixels that read so matches.
    pub fn matches(&self, reading: &Reading, pixels: u64) -> bool {
        match self {
            Comparison::Exact { sha256 } => &reading.sha256 == sha256,
            Comparison::Pattern { cells, .. } => {
                let read = reading.brightness.as_ref().map(Brightness::cells);
                read.as_ref() == Some(cells)
            }
            Comparison::Tolerance {
                max_outliers_ppm, ..
            } => reading.outliers.is_some_and(|outliers| {
                let limit = u128::from(*max_outliers_ppm) * u128::from(pixels);
                u128::from(outliers) * 1_000_000 <= limit
            }),
        }
    }

    /// Whether two frames in which a region of `pixels` pixels read so are of
    /// one stretch.
    pub fn alike(&self, one: &Reading, other: &Reading, pixels: u64) -> bool {
        match self {
            Comparison::Exact { .. } => one.sha256 == other.sha256,
            Comparison::Pattern { .. } => {
                let cells = |reading: &Reading| reading.brightness.as_ref().map(Brightness::cells);
                cells(one) == cells(other)
            }
            Comparison::Tolerance { .. } => {
                self.matches(one, pixels) == self.matches(other, pixels)
            }
        }
    }
}

/// The brightness of each cell of a region of `size` pixels cut into `cells`
/// columns and rows: the mean over the middle of the cell, a quarter of its
/// width and height left out on each side.
fn cell_brightness(bytes: &[u8], size: [usize; 2], cells: [usize; 2]) -> Vec<u8> {
    let channels = bytes.len() / (size[0] * size[1]);
    let brightness = |pixel: &[u8]| match pixel {
        [red, green, blue] => {
            let [red, green, blue] = [*red, *green, *blue].map(u64::from);
            (77 * red + 150 * green + 29 * blue) / 256
        }
        _ => pixel.first().copied().map_or(0, u64::from),
    };
    let [width, height] = [size[0] / cells[0], size[1] / cells[1]];
    let [side, top] = [width / 4, height / 4];
    let mean = |row: usize, column: usize| {
        let (mut sum, mut count) = (0, 0);
        for y in row * height + top..(row + 1) * height - top {
            let start = (y * size[0] + column * width + side) * channels;
            let line = &bytes[start..start + (width - 2 * side) * channels];
            sum += line.chunks_exact(channels).map(brightness).sum::<u64>();
            count += (width - 2 * side) as u64;
        }
        u8::try_from(sum / count).unwrap_or(u8::MAX)
    };
    let rows = (0..cells[1]).flat_map(|row| (0..cells[0]).map(move |column| (row, column)));
    rows.map(|(row, column)| mean(row, column)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of 4 by 2 pixels in every format, whose pixels have the red
    /// or the brightness 10, 11, … in reading order.
    fn frame(format: PixelFormat) -> Vec<u8> {
        let pixels = 10u8..18;
        match format {
            PixelFormat::Rgb24 => pixels.flat_map(|red| [red, 1, 2]).collect(),
            PixelFormat::Rgb32 => pixels.flat_map(|red| [red, 1, 2, 0]).collect(),
            PixelFormat::Yuy2 => pixels.flat_map(|bright| [bright, 128]).collect(),
            PixelFormat::Uyvy => pixels.flat_map(|bright| [128, bright]).collect(),
        }
    }

    #[test]
    fn a_region_has_its_own_pixels_in_every_format() {
        let area = [1, 0, 2, 2];
        for format in [PixelFormat::Rgb24, PixelFormat::Rgb32] {
            let bytes = cut(&frame(format), 4, format, area).unwrap();
            assert_eq!(bytes, [11, 1, 2, 12, 1, 2, 15, 1, 2, 16, 1, 2]);
        }
        for format in [PixelFormat::Yuy2, PixelFormat::Uyvy] {
            let bytes = cut(&frame(format), 4, format, area).unwrap();
            assert_eq!(bytes, [11, 12, 15, 16]);
        }
        let short = &frame(PixelFormat::Rgb24)[..20];
        assert_eq!(cut(short, 4, PixelFormat::Rgb24, area), None);
    }

    #[test]
    fn exact_takes_one_digest() {
        let exact = Comparison::Exact {
            sha256: Sha256::of(b"abc"),
        };
        let [same, other] = [b"abc", b"abd"].map(|bytes| exact.read(bytes, 1, 1, None));
        assert!(exact.matches(&same, 1) && !exact.matches(&other, 1));
        assert!(exact.alike(&same, &same, 1) && !exact.alike(&same, &other, 1));
        assert_eq!((same.brightness, same.outliers), (None, None));
    }

    fn pattern(columns: u32, rows: u32, cells: &str) -> Comparison {
        let cells = cells.into();
        Comparison::Pattern {
            columns,
            rows,
            cells,
        }
    }

    #[test]
    fn a_pattern_reads_the_middle_of_each_cell() {
        // Two cells of 4 by 4 pixels, dark and light in their middle 2 by 2
        // and the other way round at their edges.
        let middle = |at: usize| (1..3).contains(&at);
        let bytes: Vec<u8> = (0..4)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .map(|(x, y)| ((x >= 4) == (middle(x % 4) && middle(y))) as u8 * 255)
            .collect();
        let expected = pattern(2, 1, "01");
        let reading = expected.read(&bytes, 8, 4, None);
        assert_eq!(reading.brightness, Some(Brightness(vec![0, 255])));
        assert!(expected.matches(&reading, 32));
        assert!(!pattern(2, 1, "00").matches(&reading, 32));
    }

    #[test]
    fn a_cell_between_dark_and_light_matches_neither() {
        let read = |bright: u8| pattern(1, 1, "0").read(&[bright], 1, 1, None);
        let cells = [85, 86, 169, 170].map(|bright| read(bright).brightness.unwrap().cells());
        assert_eq!(cells, ["0", "?", "?", "1"]);
        let (dark, dim) = (read(85), read(86));
        assert!(!pattern(1, 1, "0").matches(&dim, 1) && !pattern(1, 1, "1").matches(&dim, 1));
        assert!(pattern(1, 1, "0").alike(&dark, &read(0), 1));
        assert!(!pattern(1, 1, "0").alike(&dark, &dim, 1));
        // The weights of a pixel: (77 * 10 + 150 * 20 + 29 * 30) / 256 = 18.1.
        let rgb = pattern(1, 1, "0").read(&[10, 20, 30], 1, 1, None);
        assert_eq!(rgb.brightness, Some(Brightness(vec![18])));
    }

    #[test]
    fn a_tolerance_counts_pixels_and_not_channels() {
        let tolerance = |max_outliers_ppm| Comparison::Tolerance {
            picture: "p".into(),
            max_channel_difference: 2,
            max_outliers_ppm,
        };
        let picture = [10, 10, 10, 20, 20, 20, 30, 30, 30, 40, 40, 40];
        // The first pixel is off by 2, the second by 3 in two channels.
        let bytes = [12, 8, 10, 23, 17, 20, 30, 30, 30, 40, 40, 40];
        let reading = tolerance(0).read(&bytes, 2, 2, Some(&picture));
        assert_eq!(reading.outliers, Some(1));
        assert!(tolerance(250_000).matches(&reading, 4));
        assert!(!tolerance(249_999).matches(&reading, 4));
        let same = tolerance(0).read(&picture, 2, 2, Some(&picture));
        assert!(tolerance(0).matches(&same, 4));
        assert!(tolerance(250_000).alike(&same, &reading, 4));
        assert!(!tolerance(0).alike(&same, &reading, 4));
    }

    #[test]
    fn brightness_is_written_in_pairs_of_lowercase_digits() {
        let brightness = Brightness(vec![0, 0x0A, 0xFF]);
        assert_eq!(serde_json::to_string(&brightness).unwrap(), r#""000aff""#);
        let read = |text: &str| serde_json::from_str::<Brightness>(text).ok();
        assert_eq!(read(r#""000aff""#), Some(brightness));
        for refused in [r#""000AFF""#, r#""00a""#, r#""0g""#] {
            assert_eq!(read(refused), None, "{refused}");
        }
    }
}

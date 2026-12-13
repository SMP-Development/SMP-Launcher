//! Generate the launcher icons from the same 120-unit coordinate system as ui/logo.svg.
use ico::{IconDir, IconDirEntry, IconImage, ResourceType};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::{env, fs};

const SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

fn colour(x: f64, y: f64) -> Option<[u8; 3]> {
    let r2 = (x - 60.).powi(2) + (y - 60.).powi(2);
    if r2 > 58. * 58. {
        return None;
    }
    if (45. * 45. ..=50. * 50.).contains(&r2) {
        return Some([46, 240, 225]);
    }
    if r2 > 44. * 44. {
        return Some([14, 11, 43]);
    }
    for (lo, hi) in [(66., 69.), (75., 79.), (85., 90.), (96., 103.)] {
        if (lo..hi).contains(&y) {
            return Some([18, 12, 51]);
        }
    }
    let t = ((y - 16.) / 88.).clamp(0., 1.);
    let (a, b, f) = if t < 0.45 {
        ([255., 211., 110.], [255., 122., 89.], t / 0.45)
    } else {
        ([255., 122., 89.], [255., 47., 146.], (t - 0.45) / 0.55)
    };
    Some(std::array::from_fn(|i| {
        (a[i] + (b[i] - a[i]) * f).round() as u8
    }))
}

// Sample coverage separately from RGB so a transparent edge has no dark fringe.
fn render(size: u32) -> IconImage {
    let n = (1024 / size).max(4);
    let scale = 120. / f64::from(n * size);
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut rgb = [0u32; 3];
            let mut covered = 0;
            for dy in 0..n {
                for dx in 0..n {
                    let px = (f64::from(x * n + dx) + 0.5) * scale;
                    let py = (f64::from(y * n + dy) + 0.5) * scale;
                    if let Some(sample) = colour(px, py) {
                        for i in 0..3 {
                            rgb[i] += u32::from(sample[i]);
                        }
                        covered += 1;
                    }
                }
            }
            pixels.extend(rgb.map(|v| ((v + covered / 2) / covered.max(1)) as u8));
            pixels.push(((covered * 255 + n * n / 2) / (n * n)) as u8);
        }
    }
    IconImage::from_rgba_data(size, size, pixels)
}

fn encode() -> io::Result<(Vec<u8>, Vec<u8>)> {
    let mut png = Vec::new();
    render(512).write_png(&mut png)?;
    let mut dir = IconDir::new(ResourceType::Icon);
    for size in SIZES {
        dir.add_entry(IconDirEntry::encode_as_png(&render(size))?);
    }
    let mut ico = Vec::new();
    dir.write(&mut ico)?;
    Ok((png, ico))
}

fn main() -> io::Result<()> {
    let dir = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("icons"));
    let (png, ico) = encode()?;
    fs::create_dir_all(&dir)?;
    for (name, data) in [("icon.png", png), ("icon.ico", ico)] {
        let path = dir.join(name);
        let mut out = BufWriter::new(fs::File::create(&path)?);
        out.write_all(&data)?;
        out.flush()?;
        println!("{} ({} bytes)", path.display(), data.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn png_and_all_windows_sizes_decode() -> io::Result<()> {
        let (png, ico) = encode()?;
        let image = IconImage::read_png(Cursor::new(png))?;
        assert_eq!((image.width(), image.height()), (512, 512));
        let dir = IconDir::read(Cursor::new(ico))?;
        assert_eq!(dir.entries().len(), SIZES.len());
        for (entry, side) in dir.entries().iter().zip(SIZES) {
            let frame = entry.decode()?;
            assert_eq!((frame.width(), frame.height()), (side, side));
            let rgba = frame.rgba_data();
            assert_eq!(rgba[3], 0);
            let centre = 2 * (side * side + side) as usize;
            // The 16px centre pixel spans y=60..67.5 and samples the first stripe.
            assert_eq!(rgba[centre - 4 * side as usize], 255);
            assert_eq!(rgba[centre], if side == 16 { 207 } else { 255 });
            assert_eq!(rgba[centre + 3], 255);
            assert!(rgba.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
        }
        Ok(())
    }
}

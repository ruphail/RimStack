use crate::base::atomic_file;
use crate::base::error::Error;
use image::RgbaImage;
use std::path::Path;

fn peak(picture: &RgbaImage) -> u8 {
    picture.pixels().map(|pixel| pixel[3]).max().unwrap_or(0)
}

fn raise(picture: &mut RgbaImage) {
    let peak = u32::from(peak(picture).max(1));
    for pixel in picture.pixels_mut() {
        pixel[3] = (u32::from(pixel[3]) * 255 / peak) as u8;
    }
}

fn opened(file: &Path) -> Result<RgbaImage, Error> {
    let bytes = std::fs::read(file).map_err(|e| Error::file(file, e))?;
    let picture = image::load_from_memory(&bytes);
    Ok(picture.map_err(|e| failed(file, e))?.to_rgba8())
}

fn failed(file: &Path, problem: image::ImageError) -> Error {
    Error::format(format!("{}: {problem}", file.display()))
}

pub fn peak_of(file: &Path) -> Result<u8, Error> {
    opened(file).map(|picture| peak(&picture))
}

/// The peak opacity of the picture in `file`; below `faint`, the picture is also written
/// raised to `to`.
pub fn read(file: &Path, faint: u8, to: &Path) -> Result<u8, Error> {
    let mut picture = opened(file)?;
    let found = peak(&picture);
    if (1..faint).contains(&found) {
        raise(&mut picture);
        let mut png = std::io::Cursor::new(Vec::new());
        picture
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(|e| failed(file, e))?;
        atomic_file::write(to, png.into_inner())?;
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn a_faint_picture_is_raised_and_a_strong_one_is_only_measured() {
        let tmp = tempfile::tempdir().unwrap();
        let (file, to) = (tmp.path().join("a.png"), tmp.path().join("raised.png"));
        let mut picture = RgbaImage::from_pixel(2, 1, Rgba([90, 80, 70, 12]));
        picture.put_pixel(1, 0, Rgba([9, 8, 7, 4]));
        picture.save(&file).unwrap();
        assert_eq!(read(&file, 10, &to).unwrap(), 12);
        assert!(!to.exists());
        assert_eq!(read(&file, 200, &to).unwrap(), 12);
        let raised = image::open(&to).unwrap().to_rgba8();
        assert_eq!(raised.get_pixel(0, 0).0, [90, 80, 70, 255]);
        assert_eq!(raised.get_pixel(1, 0).0, [9, 8, 7, 85]);

        RgbaImage::new(2, 1).save(&file).unwrap();
        std::fs::remove_file(&to).unwrap();
        assert_eq!(read(&file, 200, &to).unwrap(), 0);
        assert!(!to.exists(), "an empty picture has nothing to raise");
    }
}

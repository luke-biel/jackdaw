//! The project's pixel size, one for every pixel surface, read by the game at
//! startup from the file its 2D sampling sits in.

use std::path::Path;

use bevy::log::warn;
use jackdaw_surface::PixelSize;

use crate::sampling::game_settings_file;

/// The key the pixel size sits under in [`crate::GAME_SETTINGS_FILE`], in metres.
pub const PIXEL_SIZE_KEY: &str = "pixel_size";

/// The project's pixel size as the settings `file` gives it. A file or a key
/// that is missing leaves the default; one that holds no size says so.
pub fn read_pixel_size(file: &Path) -> PixelSize {
    let Ok(bytes) = std::fs::read(file) else {
        return PixelSize::default();
    };
    let settings: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(settings) => settings,
        Err(error) => {
            warn!("{}: {error}; the pixel size is the default", file.display());
            return PixelSize::default();
        }
    };
    let Some(value) = settings.get(PIXEL_SIZE_KEY) else {
        return PixelSize::default();
    };
    match value.as_f64() {
        Some(size) if size >= 0.0 => PixelSize(size as f32),
        _ => {
            warn!(
                "{}: {PIXEL_SIZE_KEY} {value} is no size in metres; it is the default",
                file.display()
            );
            PixelSize::default()
        }
    }
}

/// The pixel size of the game this process is.
pub(crate) fn project_pixel_size() -> PixelSize {
    crate::asset_base(|key| std::env::var(key).ok(), std::env::current_exe().ok())
        .map(|root| read_pixel_size(&game_settings_file(&root)))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_is_read_beside_the_other_settings_and_a_bad_one_is_the_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join(crate::GAME_SETTINGS_FILE);
        assert_eq!(read_pixel_size(&file), PixelSize::default(), "no file");
        for (text, expected) in [
            (
                r#"{ "sampling_2d": "nearest", "pixel_size": 0.2 }"#,
                PixelSize(0.2),
            ),
            (r#"{ "pixel_size": 0 }"#, PixelSize(0.0)),
            (r#"{ "sampling_2d": "nearest" }"#, PixelSize::default()),
            (r#"{ "pixel_size": -1 }"#, PixelSize::default()),
            (r#"{ "pixel_size": "big" }"#, PixelSize::default()),
            ("not json", PixelSize::default()),
        ] {
            std::fs::write(&file, text).expect("write");
            assert_eq!(read_pixel_size(&file), expected, "{text}");
        }
    }
}

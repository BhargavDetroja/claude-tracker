//! The weekly card or a receipt, once the panel has drawn it: onto the
//! clipboard, or into a file. It goes nowhere else.

use std::fs;
use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG};
use objc2_foundation::{NSData, NSDataBase64DecodingOptions, NSString};

/// Far more than a card needs.
const MOST: usize = 16 * 1024 * 1024;

/// The picture in a `data:` address, if it is a PNG.
fn picture(address: &str) -> Option<Retained<NSData>> {
    let encoded = address.strip_prefix("data:image/png;base64,")?;

    if encoded.len() > MOST {
        return None;
    }

    NSData::initWithBase64EncodedString_options(
        objc2::AnyThread::alloc(),
        &NSString::from_str(encoded),
        NSDataBase64DecodingOptions::empty(),
    )
    .filter(|data| data.to_vec().starts_with(b"\x89PNG\r\n\x1a\n"))
}

pub fn copy(address: &str) -> Result<(), String> {
    let data = picture(address).ok_or("The picture could not be drawn.")?;
    let clipboard = NSPasteboard::generalPasteboard();
    clipboard.clearContents();

    // SAFETY: a constant exported by AppKit.
    if clipboard.setData_forType(Some(&data), unsafe { NSPasteboardTypePNG }) {
        Ok(())
    } else {
        Err("The clipboard did not take the picture.".to_string())
    }
}

/// Save it under a name that is not taken, and return where.
pub fn save(address: &str, folder: &Path, name: &str) -> Result<PathBuf, String> {
    let data = picture(address).ok_or("The picture could not be drawn.")?;
    let failed = |error: std::io::Error| format!("Could not save the picture: {error}");
    fs::create_dir_all(folder).map_err(failed)?;

    let path = (1..)
        .map(|number| match number {
            1 => folder.join(format!("{name}.png")),
            _ => folder.join(format!("{name} {number}.png")),
        })
        .find(|path| !path.exists())
        .unwrap_or_else(|| folder.join(name));
    fs::write(&path, data.to_vec()).map_err(failed)?;

    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_only_pictures_and_never_over_another() {
        let dir = std::env::temp_dir().join(format!("claude-card-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // The first bytes of any PNG.
        let png = "data:image/png;base64,iVBORw0KGgo=";

        let first = save(png, &dir, "week").unwrap();
        let second = save(png, &dir, "week").unwrap();
        assert_eq!(first, dir.join("week.png"));
        assert_eq!(second, dir.join("week 2.png"));
        assert_eq!(fs::read(first).unwrap(), b"\x89PNG\r\n\x1a\n");

        assert!(save("data:image/png;base64,aGVsbG8=", &dir, "week").is_err());
        assert!(save("hello", &dir, "week").is_err());
    }
}

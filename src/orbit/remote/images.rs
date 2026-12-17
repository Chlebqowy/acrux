//! The image messages of Orbit's bridge (`image:read`, `image:upload`): the chat's images, which are
//! files of this computer, for a linked device, and the ones it attaches to a prompt.

use std::path::Path;

use base64::Engine as _;
use serde_json::{Value, json};

use crate::orbit::images::{WIRE_MAX, folder, modified_ms, read, resolve, save};

pub(super) fn reply(msg: &Value, workspace: &Path) -> Value {
    let text = |key: &str| msg[key].as_str().unwrap_or_default();
    if text("type") == "image:upload" {
        let stored = folder("uploads").ok_or_else(|| "No folder for images".to_owned()).and_then(|dir| upload(msg, &dir));
        return match stored {
            Ok(path) => json!({ "type": "image:uploaded", "path": path }),
            Err(error) => json!({ "type": "image:uploaded", "error": error }),
        };
    }
    let cwd = if text("cwd").is_empty() { workspace } else { Path::new(text("cwd")) };
    let Some(path) = resolve(text("path"), cwd) else {
        return json!({ "type": "image:content", "path": "", "error": "Image not found" });
    };
    let modified = modified_ms(&path);
    if modified.is_some() && modified == msg["mtimeMs"].as_f64() {
        return json!({ "type": "image:content", "path": path, "unchanged": true });
    }
    match read(&path, WIRE_MAX) {
        Ok(image) => json!({
            "type": "image:content", "path": path, "mime": image.mime, "mtimeMs": modified, "contentBase64": image.base64(),
        }),
        Err(error) => json!({ "type": "image:content", "path": path, "error": error }),
    }
}

fn upload(msg: &Value, dir: &Path) -> Result<String, String> {
    let data = msg["contentBase64"].as_str().unwrap_or_default();
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "Damaged image data".to_owned())?;
    save(dir, &bytes, msg["name"].as_str().unwrap_or_default()).map(|path| path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linked_device_uploads_an_image_and_reads_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(3, 3).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(png.get_ref());
        let path = upload(&json!({ "name": "pic.png", "contentBase64": data }), dir.path()).unwrap();
        let name = Path::new(&path).file_name().unwrap().to_str().unwrap();

        let got = reply(&json!({ "type": "image:read", "path": name }), dir.path());
        assert_eq!((got["path"].as_str(), got["mime"].as_str()), (Some(path.as_str()), Some("image/png")));
        assert_eq!(got["contentBase64"], data);
        let again = reply(&json!({ "type": "image:read", "path": path, "mtimeMs": got["mtimeMs"] }), dir.path());
        assert_eq!(again["unchanged"], true);

        std::fs::write(dir.path().join("secret.txt"), "not an image at all").unwrap();
        let text = reply(&json!({ "type": "image:read", "path": "secret.txt" }), dir.path());
        assert!(text["error"].is_string() && text["contentBase64"].is_null());
        assert!(upload(&json!({ "name": "x.png", "contentBase64": "bm90IGFuIGltYWdl" }), dir.path()).is_err());
    }
}

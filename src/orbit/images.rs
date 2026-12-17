//! Images in the chat, ported from `agy-pocket/bridge/images.mjs`. One form everywhere: Markdown
//! `![alt](path)` with a path on the machine the agent runs on, in replies and in prompts, so
//! history, the queue, resend and linked phones need nothing special. Each backend turns a prompt's
//! images into its agent's own input ([`prompt`]); the text keeps naming the files.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use base64::Engine as _;
use image::ImageDecoder as _;
use serde_json::{Value, json};

use super::remote::files::resolve_file;

/// Base64 of this still fits one WebSocket message of a linked phone (16 MiB).
pub const WIRE_MAX: usize = 10 * 1024 * 1024;
/// The agents' APIs refuse more than 5 MB of base64.
const AGENT_MAX: usize = 3_750_000;
const READ_MAX: u64 = 40 * 1024 * 1024;
/// Longest side of an image that had to be shrunk.
const SHRUNK_SIDE: u32 = 2000;
const NOTE: &str = "[Attached image: ";
/// The file types every agent here takes.
pub const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// An image written as Markdown in a text.
struct Found<'a> {
    alt: &'a str,
    path: &'a str,
    range: Range<usize>,
}

fn parse_at(text: &str, at: usize) -> Option<Found<'_>> {
    let rest = &text[at + 2..];
    let (alt, dest) = rest.split_once("](")?;
    if alt.contains([']', '\n']) {
        return None;
    }
    let start = text.len() - dest.len();
    let (path, len) = if let Some(quoted) = dest.strip_prefix('<') {
        let end = quoted.find(">)")?;
        (&quoted[..end], end + 3)
    } else {
        let mut depth = 0;
        let end = dest.char_indices().find_map(|(i, c)| {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => return Some(i),
                ')' => depth -= 1,
                _ => {}
            }
            None
        })?;
        (&dest[..end], end + 1)
    };
    let plain = dest.starts_with('<') || !path.contains([' ', '\t', '<', '>']);
    (plain && !path.is_empty() && !path.contains('\n')).then_some(Found { alt, path, range: at..start + len })
}

fn find(text: &str) -> Vec<Found<'_>> {
    let (mut found, mut at) = (Vec::new(), 0);
    while let Some(next) = text[at..].find("![") {
        at += next;
        match parse_at(text, at) {
            Some(image) => {
                at = image.range.end;
                found.push(image);
            }
            None => at += 2,
        }
    }
    found
}

/// Whether `path` names a file without a base folder. Only such images count as attached to a
/// prompt: a pasted README's relative image stays as written.
fn is_absolute(path: &str) -> bool {
    let b = path.as_bytes();
    path.starts_with(['/', '\\'])
        || path.starts_with("~/")
        || path.starts_with("file:")
        || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\'))
}

fn replace(text: &str, mut with: impl FnMut(&Found<'_>) -> Option<String>) -> String {
    let (mut out, mut end) = (String::new(), 0);
    for image in find(text) {
        if let Some(new) = with(&image) {
            out.push_str(&text[end..image.range.start]);
            out.push_str(&new);
            end = image.range.end;
        }
    }
    out.push_str(&text[end..]);
    out
}

/// A user message's text without its attached images, and those images as (alt, path).
pub fn split(text: &str) -> (String, Vec<(String, String)>) {
    let mut images = Vec::new();
    let rest = replace(text, |i| {
        is_absolute(i.path).then(|| {
            images.push((i.alt.to_owned(), i.path.to_owned()));
            String::new()
        })
    });
    (if images.is_empty() { rest } else { rest.trim().to_owned() }, images)
}

/// `text` on one line of a list or a title: without its attached images, or their number if there
/// is nothing else.
pub fn summary(text: &str) -> String {
    match split(text) {
        (rest, images) if rest.is_empty() && !images.is_empty() => count(images.len()),
        (rest, _) => rest,
    }
}

pub fn count(n: usize) -> String {
    if n == 1 { "1 image".to_owned() } else { format!("{n} images") }
}

pub fn markdown(alt: &str, path: &str) -> String {
    let path = if cfg!(windows) { path.replace('\\', "/") } else { path.to_owned() };
    let alt = alt.replace(['[', ']', '\r', '\n'], " ");
    let quoted = path.contains(|c: char| c.is_whitespace() || "()<>".contains(c));
    if quoted { format!("![{}](<{path}>)", alt.trim()) } else { format!("![{}]({path})", alt.trim()) }
}

/// The type by content, not by name: what the app and every agent here can decode.
pub fn mime(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        _ if bytes.len() < 12 => None,
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// An absolute path for what a model or the user wrote: `file://`, `~`, relative to `cwd`, `%20`.
pub fn resolve(raw: &str, cwd: &Path) -> Option<PathBuf> {
    let raw = raw.trim();
    let scheme = raw.split_once(':').is_some_and(|(s, _)| s.len() > 1 && s.bytes().all(|b| b.is_ascii_alphanumeric()));
    if scheme && !raw.starts_with("file:") {
        return None;
    }
    let path = resolve_file(raw, cwd)?;
    if !path.exists() && raw.contains('%') && !scheme {
        let decoded = resolve_file(&super::remote::files::percent_decode(raw), cwd)?;
        if decoded.exists() {
            return Some(decoded);
        }
    }
    Some(path)
}

pub struct Image {
    pub path: PathBuf,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

impl Image {
    pub fn base64(&self) -> String {
        base64::engine::general_purpose::STANDARD.encode(&self.bytes)
    }
}

/// Decodes the first frame, upright and no larger than `max_side`.
pub fn decode(bytes: &[u8], max_side: u32) -> Result<image::DynamicImage, String> {
    let read = || -> image::ImageResult<image::DynamicImage> {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        limits.max_alloc = Some(512 * 1024 * 1024);
        reader.limits(limits);
        let mut decoder = reader.into_decoder()?;
        let turn = decoder.orientation()?;
        let mut img = image::DynamicImage::from_decoder(decoder)?;
        img.apply_orientation(turn);
        Ok(img)
    };
    let img = read().map_err(|_| "This image couldn’t be decoded".to_owned())?;
    let large = img.width().max(img.height()) > max_side;
    Ok(if large { img.resize(max_side, max_side, image::imageops::FilterType::Triangle) } else { img })
}

/// Reads an image file, shrunk to a JPEG if it is larger than `limit` bytes.
pub fn read(path: &Path, limit: usize) -> Result<Image, String> {
    let meta = std::fs::metadata(path).map_err(|_| "Image not found".to_owned())?;
    if !meta.is_file() {
        return Err("Not an image file".to_owned());
    }
    if meta.len() > READ_MAX {
        return Err(format!("Image too large ({} MB)", meta.len() / 1_048_576));
    }
    let (mime, bytes) = within(std::fs::read(path).map_err(|e| e.to_string())?, limit)?;
    Ok(Image { path: path.to_owned(), mime, bytes })
}

/// The type and bytes of an image: its own, or a shrunk JPEG's if it is larger than `limit` bytes.
pub fn within(bytes: Vec<u8>, limit: usize) -> Result<(&'static str, Vec<u8>), String> {
    let mime = mime(&bytes).ok_or("Not a PNG, JPEG, GIF or WebP image")?;
    if bytes.len() <= limit {
        return Ok((mime, bytes));
    }
    let mut small = Vec::new();
    let rgb = decode(&bytes, SHRUNK_SIDE)?.into_rgb8();
    rgb.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut small, 88)).map_err(|e| e.to_string())?;
    if small.len() > limit {
        return Err("Image too large".to_owned());
    }
    Ok(("image/jpeg", small))
}

pub fn modified_ms(path: &Path) -> Option<f64> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(time.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs_f64() * 1000.0)
}

/// Where Acrux keeps images it was given as data: `uploads` (pasted, or sent by a phone) and
/// `generated` (by an ACP agent). Chats refer to them, so nothing here deletes them.
pub fn folder(kind: &str) -> Option<PathBuf> {
    Some(crate::state_dir()?.join("images").join(kind))
}

/// Writes `bytes` into `dir` under a name made of `name` and their hash, which needs no escaping in
/// Markdown. The same image is stored once.
pub fn save(dir: &Path, bytes: &[u8], name: &str) -> Result<PathBuf, String> {
    let mime = mime(bytes).ok_or("Not a PNG, JPEG, GIF or WebP image")?;
    if bytes.len() > WIRE_MAX {
        return Err("Image too large".to_owned());
    }
    let stem = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = stem.rsplit_once('.').map_or(stem, |(stem, _)| stem);
    let stem: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' }).take(40).collect();
    let stem = Some(stem.trim_matches('-')).filter(|s| !s.is_empty()).unwrap_or("image");
    let hash: String = ring::digest::digest(&ring::digest::SHA256, bytes).as_ref()[..6].iter().map(|b| format!("{b:02x}")).collect();
    let ext = if mime == "image/jpeg" { "jpg" } else { &mime[6..] };
    let file = dir.join(format!("{stem}-{hash}.{ext}"));
    if !file.exists() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        // Written aside first, so a cut-off write never passes for the stored image.
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut temp, bytes).map_err(|e| e.to_string())?;
        temp.persist(&file).map_err(|e| e.to_string())?;
    }
    Ok(file)
}

/// What an agent gets for a prompt: its attached images, and the text naming their files in place,
/// so the agent can also edit or copy them. Images that can't be read stay as written.
pub fn prompt(text: &str) -> (String, Vec<Image>) {
    let mut images = Vec::new();
    let text = replace(text, |i| {
        let path = is_absolute(i.path).then(|| resolve(i.path, Path::new("")))??;
        let image = read(&path, AGENT_MAX).ok()?;
        images.push(image);
        Some(format!("{NOTE}{}]", path.display()))
    });
    (text, images)
}

/// A prompt read back from an agent's own transcript, with the images [`prompt`] took out.
pub fn restore(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, tail)) = rest.split_once(NOTE) {
        let Some((path, after)) = tail.split_once(']').filter(|(path, _)| !path.contains('\n')) else { break };
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        out.push_str(before);
        out.push_str(&markdown(name, path));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The content of a Claude user message.
pub fn claude_content(text: &str) -> Value {
    let (text, images) = prompt(text);
    if images.is_empty() {
        return json!(text);
    }
    let mut blocks: Vec<Value> = images
        .iter()
        .map(|i| json!({ "type": "image", "source": { "type": "base64", "media_type": i.mime, "data": i.base64() } }))
        .collect();
    blocks.push(json!({ "type": "text", "text": text }));
    json!(blocks)
}

/// The content of an ACP prompt; `images`: the agent takes image blocks.
pub fn acp_content(text: &str, images: bool) -> Value {
    let (text, found) = prompt(text);
    let mut blocks = vec![json!({ "type": "text", "text": text })];
    if images {
        blocks.extend(found.iter().map(|i| json!({ "type": "image", "mimeType": i.mime, "data": i.base64() })));
    }
    json!(blocks)
}

/// The reply text for an image an ACP agent sent as data or as a link to a file.
pub fn from_acp(content: &Value) -> Option<String> {
    if content["type"] != "image" {
        return None;
    }
    let path = match content["data"].as_str().filter(|data| !data.is_empty()) {
        Some(data) => {
            let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
            save(&folder("generated")?, &bytes, "image").ok()?.display().to_string()
        }
        None => content["uri"].as_str().filter(|uri| is_absolute(uri))?.to_owned(),
    };
    Some(format!("\n\n{}\n\n", markdown("Generated image", &path)))
}

/// Tool output without image data, which is of no use as text and would bloat the saved session.
pub fn strip_data(content: &Value) -> Value {
    let Some(blocks) = content.as_array() else { return content.clone() };
    blocks.iter().map(|b| if b["type"] == "image" { json!({ "type": "text", "text": "[image]" }) } else { b.clone() }).collect()
}

/// The images Codex generated in `thread` since `start` that `reply` doesn't show yet, neither by
/// path nor as a copy made elsewhere: `codex exec --json` never reports them.
pub fn codex_generated(thread: &str, start: SystemTime, reply: &str, cwd: &Path) -> Vec<PathBuf> {
    let home = std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(|| Some(crate::storage::home()?.join(".codex")));
    let Some(home) = home.filter(|_| !thread.is_empty() && !thread.contains(['/', '\\'])) else { return Vec::new() };
    not_shown(&home.join("generated_images").join(thread), start, reply, cwd)
}

fn not_shown(dir: &Path, start: SystemTime, reply: &str, cwd: &Path) -> Vec<PathBuf> {
    let mut made: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .filter(|(time, path)| *time >= start && has_extension(path))
        .collect();
    made.sort();
    let shown: Vec<PathBuf> = find(reply).iter().filter_map(|i| resolve(i.path, cwd)).collect();
    let size = |path: &Path| std::fs::metadata(path).map(|m| m.len()).ok();
    let same = |a: &Path, b: &Path| {
        a == b || (size(a).is_some() && size(a) == size(b) && std::fs::read(a).ok() == std::fs::read(b).ok())
    };
    made.into_iter().map(|(_, path)| path).filter(|path| !shown.iter().any(|s| same(path, s))).collect()
}

pub fn has_extension(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(side: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(side, side, image::Rgba([200, 30, 20, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_prompts_images_reach_the_agent_and_come_back_from_its_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a (1) b.png");
        std::fs::write(&file, png(20)).unwrap();
        let written = format!("What is this?\n\n{}", markdown("a (1) b.png", file.to_str().unwrap()));
        let (text, images) = prompt(&written);
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].mime, "image/png");
        assert_eq!(text, format!("What is this?\n\n[Attached image: {}]", file.display()));
        assert_eq!(restore(&text), written);

        let claude = claude_content(&written);
        assert_eq!(claude[0]["source"]["media_type"], "image/png");
        assert_eq!(claude[1]["text"], text);
        assert_eq!(claude_content("hi"), json!("hi"));
        assert_eq!(acp_content(&written, false).as_array().unwrap().len(), 1);
        assert_eq!(acp_content(&written, true)[1]["mimeType"], "image/png");
    }

    #[test]
    fn only_readable_absolute_images_count_as_attached() {
        for text in ["![x](docs/x.png)", "![x](/no/such.png)", "![x](https://e.com/x.png)", "a ![ b", "![x](", "![alt](/absolute/path)"] {
            let (out, images) = prompt(text);
            assert_eq!(out, text);
            assert!(images.is_empty());
        }
        let (text, images) = split("Look\n\n![a](/tmp/a(1).png)\n![b c](</tmp/b c.png>)");
        assert_eq!(text, "Look");
        assert_eq!(images, [("a".into(), "/tmp/a(1).png".into()), ("b c".into(), "/tmp/b c.png".into())]);
        assert_eq!(split(" keeps  ![rel](x.png) "), (" keeps  ![rel](x.png) ".into(), vec![]));
        assert_eq!(summary("![a](/a.png)\n![b](/b.png)"), "2 images");
        assert_eq!(summary("Fix it ![a](/a.png)"), "Fix it");
    }

    #[test]
    fn large_images_shrink_and_equal_ones_are_stored_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut noise = image::RgbImage::new(2400, 600);
        for (x, y, p) in noise.enumerate_pixels_mut() {
            *p = image::Rgb([(x * 7 + y * 13) as u8, (x * y) as u8, (x ^ y) as u8]);
        }
        let file = dir.path().join("noise.png");
        noise.save(&file).unwrap();
        let limit = std::fs::metadata(&file).unwrap().len() as usize - 1;
        let small = read(&file, limit).unwrap();
        assert_eq!(small.mime, "image/jpeg");
        assert_eq!(decode(&small.bytes, 9999).unwrap().width(), SHRUNK_SIDE);
        assert_eq!(read(&file, limit + 1).unwrap().mime, "image/png");

        let first = save(dir.path(), &png(8), "../My photo.PNG").unwrap();
        assert!(first.file_name().unwrap().to_str().unwrap().starts_with("My-photo-"), "{first:?}");
        assert_eq!(save(dir.path(), &png(8), "My photo.png").unwrap(), first);
        assert!(save(dir.path(), b"not an image", "x").is_err());
        assert!(read(&dir.path().join("gone.png"), 10).is_err());
    }

    #[test]
    fn generated_images_the_reply_already_shows_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let start = SystemTime::now() - std::time::Duration::from_secs(5);
        std::fs::write(dir.path().join("one.png"), png(8)).unwrap();
        std::fs::write(dir.path().join("two.png"), png(9)).unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        let cwd = tempfile::tempdir().unwrap();
        std::fs::copy(dir.path().join("one.png"), cwd.path().join("copy.png")).unwrap();
        let left = not_shown(dir.path(), start, "Here: ![it](copy.png)", cwd.path());
        assert_eq!(left, [dir.path().join("two.png")]);
        assert!(not_shown(dir.path(), SystemTime::now() + std::time::Duration::from_secs(5), "", cwd.path()).is_empty());
    }

    #[test]
    fn tool_output_loses_image_data() {
        let content = json!([{ "type": "image", "source": { "data": "AAAA" } }, { "type": "text", "text": "ok" }]);
        assert_eq!(strip_data(&content), json!([{ "type": "text", "text": "[image]" }, { "type": "text", "text": "ok" }]));
        assert_eq!(strip_data(&json!("plain")), json!("plain"));
    }
}

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Serialize;
use std::{
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
};
use uuid::Uuid;

const MAX_BYTES: usize = 20 * 1024 * 1024;
const PATH_ERROR: &str = "Ruta de adjunto fuera de la carpeta de chats.";
const SIZE_ERROR: &str = "La imagen supera el límite de 20 MB.";
const FORMAT_ERROR: &str = "Formato de imagen no admitido.";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedAttachment {
    pub(crate) path: String,
    width: u32,
    height: u32,
    size_bytes: usize,
}

fn extension(mime: &str) -> Option<&'static str> {
    match mime {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

fn mime(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

// Check each directory before descending so a junction or symlink cannot redirect a write.
async fn child_directory(parent: &Path, name: &str, create: bool) -> Result<Option<PathBuf>, String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(PATH_ERROR.into());
    }
    let path = parent.join(name);
    if create {
        match fs::create_dir(&path).await {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    let resolved = match fs::canonicalize(&path).await {
        Ok(resolved) => resolved,
        Err(error) if !create && error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if resolved != path || !fs::metadata(&resolved).await.is_ok_and(|meta| meta.is_dir()) {
        return Err(PATH_ERROR.into());
    }
    Ok(Some(resolved))
}

async fn attachment_directory(
    app_dir: &Path,
    chat_id: &str,
    create: bool,
) -> Result<Option<PathBuf>, String> {
    let app_dir = fs::canonicalize(app_dir)
        .await
        .map_err(|error| error.to_string())?;
    let Some(chats) = child_directory(&app_dir, "chats", false).await? else {
        return Err(PATH_ERROR.into());
    };
    let Some(chat) = child_directory(&chats, chat_id, create).await? else {
        return Ok(None);
    };
    child_directory(&chat, "attachments", create).await
}

pub async fn save(
    app_dir: &Path,
    chat_id: &str,
    data_base64: &str,
    mime: &str,
) -> Result<SavedAttachment, String> {
    let ext = extension(mime).ok_or(FORMAT_ERROR)?;
    if data_base64.len() > MAX_BYTES.div_ceil(3) * 4 {
        return Err(SIZE_ERROR.into());
    }
    let bytes = STANDARD.decode(data_base64).map_err(|error| error.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err(SIZE_ERROR.into());
    }
    let (width, height) = dimensions(ext, &bytes).ok_or("Cabecera de imagen inválida.")?;
    let directory = attachment_directory(app_dir, chat_id, true)
        .await?
        .ok_or(PATH_ERROR)?;
    let path = directory.join(format!("{}.{ext}", Uuid::new_v4()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .await
        .map_err(|error| error.to_string())?;
    if let Err(error) = file.write_all(&bytes).await {
        drop(file);
        let _ = fs::remove_file(&path).await;
        return Err(error.to_string());
    }
    Ok(SavedAttachment {
        path: crate::models::display_path(&path),
        width,
        height,
        size_bytes: bytes.len(),
    })
}

async fn read_path(app_dir: &Path, path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return Err(PATH_ERROR.into());
    }
    let app_dir = fs::canonicalize(app_dir)
        .await
        .map_err(|error| error.to_string())?;
    let chats = child_directory(&app_dir, "chats", false).await?.ok_or(PATH_ERROR)?;
    let path = fs::canonicalize(path).await.map_err(|error| error.to_string())?;
    if !path.starts_with(&chats) || !fs::metadata(&path).await.is_ok_and(|meta| meta.is_file()) {
        return Err(PATH_ERROR.into());
    }
    Ok(path)
}

pub async fn data_url(app_dir: &Path, path: &Path) -> Result<String, String> {
    let path = read_path(app_dir, path).await?;
    let mime = mime(&path).ok_or(FORMAT_ERROR)?;
    let file = fs::File::open(&path).await.map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| error.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err(SIZE_ERROR.into());
    }
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

pub async fn delete(app_dir: &Path, chat_id: &str) -> Result<(), String> {
    if let Some(directory) = attachment_directory(app_dir, chat_id, false).await? {
        match fs::remove_dir_all(&directory).await {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(())
}

fn dimensions(ext: &str, bytes: &[u8]) -> Option<(u32, u32)> {
    let le16 = |start: usize| {
        Some(u32::from(u16::from_le_bytes(
            bytes.get(start..start + 2)?.try_into().ok()?,
        )))
    };
    let be32 = |start: usize| {
        Some(u32::from_be_bytes(
            bytes.get(start..start + 4)?.try_into().ok()?,
        ))
    };
    let (width, height) = match ext {
        "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR") => (be32(16)?, be32(20)?),
        "gif" if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") => (le16(6)?, le16(8)?),
        "jpg" if bytes.starts_with(b"\xff\xd8") => jpeg_dimensions(&bytes[2..])?,
        "webp" => webp_dimensions(bytes)?,
        _ => return None,
    };
    (width > 0 && height > 0).then_some((width, height))
}

fn jpeg_dimensions(mut bytes: &[u8]) -> Option<(u32, u32)> {
    while let Some(rest) = bytes.strip_prefix(&[0xff]) {
        let marker = *rest.first()?;
        bytes = &rest[1..];
        match marker {
            0xff => {
                bytes = rest;
                continue;
            }
            0x01 | 0xd0..=0xd7 => continue,
            0x00 | 0xd8..=0xda => return None,
            _ => {}
        }
        let len = usize::from(u16::from_be_bytes(bytes.get(..2)?.try_into().ok()?));
        if len < 2 {
            return None;
        }
        let segment = bytes.get(..len)?;
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let height = u16::from_be_bytes(segment.get(3..5)?.try_into().ok()?);
            let width = u16::from_be_bytes(segment.get(5..7)?.try_into().ok()?);
            return Some((u32::from(width), u32::from(height)));
        }
        bytes = &bytes[len..];
    }
    None
}

fn webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let len = u32::from_le_bytes(bytes.get(16..20)?.try_into().ok()?) as usize;
    let chunk = bytes.get(20..)?.get(..len)?;
    match bytes.get(12..16)? {
        b"VP8X" => {
            let le24 = |offset: usize| {
                let [a, b, c] = <[u8; 3]>::try_from(chunk.get(offset..offset + 3)?).ok()?;
                Some(1 + u32::from_le_bytes([a, b, c, 0]))
            };
            Some((le24(4)?, le24(7)?))
        }
        b"VP8L" if chunk.first() == Some(&0x2f) => {
            let bits = u32::from_le_bytes(chunk.get(1..5)?.try_into().ok()?);
            Some((1 + (bits & 0x3fff), 1 + ((bits >> 14) & 0x3fff)))
        }
        b"VP8 " if chunk.get(3..6)? == [0x9d, 0x01, 0x2a] => {
            let width = u16::from_le_bytes(chunk.get(6..8)?.try_into().ok()?) & 0x3fff;
            let height = u16::from_le_bytes(chunk.get(8..10)?.try_into().ok()?) & 0x3fff;
            Some((u32::from(width), u32::from(height)))
        }
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const GIF_BASE64: &str = "R0lGODlhAgADAA==";

    pub(crate) struct TempChats(pub(crate) PathBuf);

    impl TempChats {
        pub(crate) fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("myai-test-{}", Uuid::new_v4()));
            std::fs::create_dir_all(dir.join("chats")).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempChats {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn saves_reads_and_deletes_attachments_inside_chats() {
        let app = TempChats::new();
        let saved = save(&app.0, "my-chat", GIF_BASE64, "image/gif").await.unwrap();
        assert_eq!((saved.width, saved.height, saved.size_bytes), (2, 3, 10));
        let path = Path::new(&saved.path);
        assert!(path.ends_with(Path::new("attachments").join(path.file_name().unwrap())));
        assert_eq!(
            data_url(&app.0, path).await.unwrap(),
            format!("data:image/gif;base64,{GIF_BASE64}")
        );
        delete(&app.0, "my-chat").await.unwrap();
        assert!(!path.exists());
        delete(&app.0, "my-chat").await.unwrap();
    }

    #[tokio::test]
    async fn rejects_external_and_traversal_paths() {
        let app = TempChats::new();
        let outside = app.0.join("outside.gif");
        fs::write(&outside, STANDARD.decode(GIF_BASE64).unwrap()).await.unwrap();
        assert!(data_url(&app.0, &outside).await.is_err());
        assert!(data_url(&app.0, &app.0.join("chats/../outside.gif")).await.is_err());
        assert!(data_url(&app.0, Path::new("relative.gif")).await.is_err());
        for id in ["..", "../outside", r"a\..\b", "C:outside", ""] {
            assert!(save(&app.0, id, GIF_BASE64, "image/gif").await.is_err());
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rejects_symlinks_to_external_attachment_paths() {
        let app = TempChats::new();
        let outside = app.0.join("outside");
        fs::create_dir(&outside).await.unwrap();
        fs::write(outside.join("file.gif"), STANDARD.decode(GIF_BASE64).unwrap()).await.unwrap();
        let link = app.0.join("chats/linked");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert!(data_url(&app.0, &link.join("file.gif")).await.is_err());
        assert!(save(&app.0, "linked", GIF_BASE64, "image/gif").await.is_err());
        assert!(delete(&app.0, "linked").await.is_err());
        assert!(!outside.join("attachments").exists());
    }

    #[test]
    fn reads_png_jpeg_and_webp_headers() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x01\0\0\0\0\x80";
        assert_eq!(dimensions("png", png), Some((256, 128)));
        let jpeg = b"\xff\xd8\xff\xe0\0\x02\xff\xc2\0\x08\x08\0\x03\0\x02\x01";
        assert_eq!(dimensions("jpg", jpeg), Some((2, 3)));
        let webp = b"RIFF\x16\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\x01\0\0\x02\0\0";
        assert_eq!(dimensions("webp", webp), Some((2, 3)));
        assert_eq!(dimensions("png", &png[..20]), None);
        assert_eq!(dimensions("jpg", &jpeg[..13]), None);
        assert_eq!(dimensions("webp", &webp[..20]), None);
    }
}

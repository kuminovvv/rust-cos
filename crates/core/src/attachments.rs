//! Explicitly selected, bounded snapshots. Never read arbitrary paths from an agent response.
use std::{fs::File, io::Read, path::Path};

pub const MAX_ATTACHMENTS: usize = 4;
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Png,
    Jpeg,
}

impl Kind {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Png => "png",
            Self::Jpeg => "jpeg",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Attachment {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct AttachmentInfo {
    pub id: Option<i64>,
    pub name: String,
    pub bytes: usize,
}

impl Attachment {
    pub fn is_image(&self) -> bool {
        self.kind != Kind::Text
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let name = path
            .file_name()
            .ok_or("Не указано имя файла")?
            .to_string_lossy()
            .into_owned();
        let file = File::open(path).map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > MAX_IMAGE_BYTES as u64 {
            return Err("Выберите обычный файл размером до 8 МБ".into());
        }
        let mut bytes = Vec::new();
        file.take((MAX_IMAGE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Self::from_bytes(name, bytes)
    }

    pub(crate) fn from_bytes(name: String, bytes: Vec<u8>) -> Result<Self, String> {
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            return Err("Пустой или слишком большой файл".into());
        }
        let kind = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Kind::Png
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Kind::Jpeg
        } else if bytes.len() <= MAX_TEXT_BYTES
            && !bytes.contains(&0)
            && std::str::from_utf8(&bytes).is_ok()
        {
            Kind::Text
        } else {
            return Err("Поддерживаются PNG/JPEG до 8 МБ и текст UTF-8 до 64 КБ".into());
        };
        Ok(Self { name, kind, bytes })
    }

    pub fn info(&self) -> AttachmentInfo {
        AttachmentInfo {
            id: None,
            name: self.name.clone(),
            bytes: self.bytes.len(),
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn suggested_name(&self) -> String {
        // Never derive a destination directory from attachment metadata.
        let name = self.name.rsplit(['/', '\\']).next().unwrap_or("").trim();
        if name.is_empty() || name == "." || name == ".." || name.contains(':') {
            return format!("attachment.{}", self.kind.key());
        }
        name.to_owned()
    }

    pub fn save_copy(&self, path: &Path) -> Result<(), String> {
        use std::io::Write;
        if !path.is_absolute() || path.file_name().is_none() {
            return Err("Укажите полный путь к новому файлу".into());
        }
        let parent = path.parent().ok_or("Не указана папка")?;
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        temp.write_all(&self.bytes)
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        temp.persist_noclobber(path)
            .map_err(|e| format!("Не удалось сохранить копию: {}", e.error))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_text_and_image_detection() {
        let a = Attachment::from_bytes("notes.txt".into(), "Пример".as_bytes().to_vec()).unwrap();
        assert_eq!(a.kind, Kind::Text);
        assert_eq!(a.info().name, "notes.txt");
        assert!(Attachment::from_bytes("binary".into(), vec![0, 1, 2]).is_err());
        assert!(
            Attachment::from_bytes("large.txt".into(), vec![b'a'; MAX_TEXT_BYTES + 1]).is_err()
        );
        assert_eq!(
            Attachment::from_bytes("image.png".into(), b"\x89PNG\r\n\x1a\n".to_vec())
                .unwrap()
                .kind,
            Kind::Png
        );
    }
}

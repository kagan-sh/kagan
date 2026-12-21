use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kg_domain::{ATTACHMENT_EMBED_MAX_BYTES, ATTACHMENT_MAX_BYTES, Attachment, ThreadId};

use super::client::FileSupport;
use super::wire::{
    ContentBlock, EmbeddedResource, EmbeddedResourceResource, ImageContent, ResourceLink,
    TextContent, TextResourceContents,
};

pub(super) struct Prepared {
    pub(super) blocks: Vec<ContentBlock>,
    pub(super) stored: Vec<Attachment>,
}

// A file the agent cannot take is refused before anything is written, so the person keeps their
// draft and no copy is orphaned.
pub(super) fn check(attachments: &[Attachment], support: FileSupport) -> Result<(), String> {
    if support.images {
        return Ok(());
    }
    match attachments
        .iter()
        .find(|file| matches!(file, Attachment::Image { .. }))
    {
        Some(Attachment::Image { name, .. }) => Err(format!(
            "this agent cannot take images, so {name} was not sent; remove it, or use an agent that can"
        )),
        _ => Ok(()),
    }
}

// A prompt with no files needs no folder and no copy, so it never waits on the environment.
pub(super) fn text_only(text: String) -> Prepared {
    let blocks = if text.is_empty() {
        Vec::new()
    } else {
        vec![ContentBlock::Text(TextContent::new(text))]
    };
    Prepared {
        blocks,
        stored: Vec::new(),
    }
}

pub(super) fn prepare(
    thread: &ThreadId,
    text: String,
    attachments: Vec<Attachment>,
    support: FileSupport,
    folder: &Path,
    data_dir: &Path,
) -> Result<Prepared, String> {
    let Prepared {
        mut blocks,
        mut stored,
    } = text_only(text);
    blocks.reserve(attachments.len());
    stored.reserve(attachments.len());
    let folder_dir = data_dir.join("attachments").join(&thread.0);
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    for (index, attachment) in attachments.into_iter().enumerate() {
        // A mention rides with the words as its own block, never as a copied file.
        match attachment {
            Attachment::Mention { .. } => {}
            Attachment::Image {
                name,
                mime_type,
                data,
                uri,
                ..
            } => {
                let (block, kept) =
                    prepare_image((name, mime_type, data, uri), folder, &folder_dir, at, index)?;
                blocks.push(block);
                stored.push(kept);
            }
            Attachment::File {
                name,
                uri,
                mime_type,
                ..
            } => {
                let (block, kept) = prepare_file(
                    (name, uri, mime_type),
                    support,
                    folder,
                    &folder_dir,
                    at,
                    index,
                )?;
                blocks.push(block);
                stored.push(kept);
            }
        }
    }
    Ok(Prepared { blocks, stored })
}

fn prepare_image(
    (name, mime_type, data, uri): (String, String, String, Option<String>),
    folder: &Path,
    dir: &Path,
    at: u128,
    index: usize,
) -> Result<(ContentBlock, Attachment), String> {
    let (copy, bytes, size) = if data.is_empty() {
        let source = resolve(
            uri.as_deref()
                .ok_or_else(|| format!("{name} is not valid image data"))?,
            folder,
        );
        let (copy, copied) = copy_source(&source, dir, at, index, &name)?;
        let bytes =
            read_bounded(&copy, ATTACHMENT_MAX_BYTES, &name)?.ok_or_else(|| over_limit(&name))?;
        (copy, bytes, copied)
    } else {
        let bytes = kg_domain::base64::decode(&data)
            .map_err(|_| format!("{name} is not valid image data"))?;
        if bytes.len() as u64 > ATTACHMENT_MAX_BYTES {
            return Err(over_limit(&name));
        }
        let size = bytes.len() as u64;
        let copy = copy(dir, at, index, &name, &bytes)?;
        (copy, bytes, size)
    };
    let block = ContentBlock::Image(
        ImageContent::new(kg_domain::base64::encode(&bytes), mime_type.clone())
            .uri(file_uri(&copy)),
    );
    let kept = Attachment::Image {
        name,
        mime_type,
        data: String::new(),
        uri: Some(copy.display().to_string()),
        size,
    };
    Ok((block, kept))
}

fn prepare_file(
    (name, uri, mime): (String, String, Option<String>),
    support: FileSupport,
    folder: &Path,
    dir: &Path,
    at: u128,
    index: usize,
) -> Result<(ContentBlock, Attachment), String> {
    let source = resolve(&uri, folder);
    let (copy, size) = copy_source(&source, dir, at, index, &name)?;
    let link = file_uri(&copy);
    let block = if support.embedded && size <= ATTACHMENT_EMBED_MAX_BYTES {
        match read_bounded(&copy, size, &name)? {
            Some(bytes) => match text_of(&bytes) {
                Some(text) => ContentBlock::Resource(EmbeddedResource::new(
                    EmbeddedResourceResource::TextResourceContents(
                        TextResourceContents::new(text, link.clone()).mime_type(mime.clone()),
                    ),
                )),
                None => resource_link(name.clone(), link, mime.clone(), size),
            },
            None => resource_link(name.clone(), link, mime.clone(), size),
        }
    } else {
        resource_link(name.clone(), link, mime.clone(), size)
    };
    let kept = Attachment::File {
        name,
        uri: copy.display().to_string(),
        mime_type: mime,
        size,
    };
    Ok((block, kept))
}

fn copy_source(
    source: &Path,
    dir: &Path,
    at: u128,
    index: usize,
    name: &str,
) -> Result<(PathBuf, u64), String> {
    let metadata =
        std::fs::metadata(source).map_err(|error| format!("{name} could not be read: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("{name} is not a file"));
    }
    if metadata.len() > ATTACHMENT_MAX_BYTES {
        return Err(over_limit(name));
    }
    let copy = claim(dir, at, index, name)?;
    let copied = match std::fs::copy(source, &copy) {
        Ok(copied) => copied,
        Err(error) => {
            remove_copy(&copy);
            return Err(format!("{name} could not be kept: {error}"));
        }
    };
    if copied > ATTACHMENT_MAX_BYTES {
        remove_copy(&copy);
        return Err(over_limit(name));
    }
    Ok((copy, copied))
}

fn remove_copy(copy: &Path) {
    if let Some(parent) = copy.parent() {
        _ = std::fs::remove_dir_all(parent);
    }
}

fn read_bounded(path: &Path, limit: u64, name: &str) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read as _;

    let file =
        std::fs::File::open(path).map_err(|error| format!("{name} could not be read: {error}"))?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{name} could not be read: {error}"))?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

fn resource_link(name: String, uri: String, mime: Option<String>, size: u64) -> ContentBlock {
    let mut link = ResourceLink::new(name, uri);
    link.mime_type = mime;
    link.size = Some(i64::try_from(size).unwrap_or(i64::MAX));
    ContentBlock::ResourceLink(link)
}

fn resolve(uri: &str, folder: &Path) -> PathBuf {
    let path = Path::new(uri);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        folder.join(path)
    }
}

fn over_limit(name: &str) -> String {
    format!(
        "{name} is over the {} MiB limit for one file",
        ATTACHMENT_MAX_BYTES >> 20
    )
}

fn claim(dir: &Path, at: u128, index: usize, name: &str) -> Result<PathBuf, String> {
    let name = Path::new(name)
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("file");
    // Each copy keeps the name it came with, in a folder of its own, so Preview and the card
    // name the file alike. Two prompts can start in the same millisecond, so the folder is
    // claimed rather than reused: the loser takes the next number instead of writing over the
    // first prompt's copy.
    std::fs::create_dir_all(dir).map_err(|error| format!("the attachment folder: {error}"))?;
    let mut folder = dir.join(format!("{at}-{index}"));
    let mut nth = 0;
    loop {
        match std::fs::create_dir(&folder) {
            Ok(()) => break,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                nth += 1;
                folder = dir.join(format!("{at}-{index}-{nth}"));
            }
            Err(error) => return Err(format!("the attachment folder: {error}")),
        }
    }
    Ok(folder.join(name))
}

fn copy(dir: &Path, at: u128, index: usize, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let path = claim(dir, at, index, name)?;
    if let Err(error) = std::fs::write(&path, bytes) {
        remove_copy(&path);
        return Err(format!("{name} could not be kept: {error}"));
    }
    Ok(path)
}

fn text_of(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?;
    let clean = text
        .chars()
        .all(|ch| !ch.is_control() || matches!(ch, '\n' | '\r' | '\t'));
    clean.then_some(text)
}

fn file_uri(path: &Path) -> String {
    use std::fmt::Write as _;

    // A file URI names the path from its root with `/`, so a Windows separator and drive colon
    // are rewritten rather than encoded into a URI an agent cannot open. A path that starts with
    // two slashes names a share, which goes in the URI's authority with one slash.
    let path = path.to_string_lossy().replace('\\', "/");
    let path = if let Some(share) = path.strip_prefix("//") {
        share.to_owned()
    } else if path.starts_with('/') {
        path
    } else {
        format!("/{path}")
    };
    let mut uri = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':') {
            uri.push(byte.into());
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::super::client::FileSupport;
    use super::super::wire::ContentBlock;
    use super::{copy, file_uri, prepare};
    use kg_domain::{Attachment, ThreadId};
    use std::path::Path;

    #[test]
    fn two_copies_from_one_millisecond_keep_their_own_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let first = copy(dir.path(), 7, 0, "note.txt", b"one").unwrap();
        let second = copy(dir.path(), 7, 0, "note.txt", b"two").unwrap();
        assert_ne!(first, second, "a second prompt takes its own folder");
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
    }

    #[test]
    fn a_large_text_file_is_copied_and_linked_without_embedding() {
        let folder = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let source = folder.path().join("big.txt");
        let bytes = vec![b'a'; 2 * 1024 * 1024];
        std::fs::write(&source, &bytes).unwrap();
        let prepared = prepare(
            &ThreadId("thr_big".into()),
            String::new(),
            vec![Attachment::File {
                name: "big.txt".into(),
                uri: source.display().to_string(),
                mime_type: Some("text/plain".into()),
                size: bytes.len() as u64,
            }],
            FileSupport {
                images: true,
                embedded: true,
            },
            folder.path(),
            data.path(),
        )
        .unwrap();
        let ContentBlock::ResourceLink(link) = &prepared.blocks[0] else {
            panic!("a file over the embed cap stays a link");
        };
        assert_eq!(link.name, "big.txt");
        assert_eq!(
            link.size,
            Some(i64::try_from(bytes.len()).expect("a size that fits"))
        );
        let Attachment::File { uri, size, .. } = &prepared.stored[0] else {
            panic!("a file attachment");
        };
        assert_eq!(*size, bytes.len() as u64);
        assert_eq!(std::fs::read(uri).unwrap(), bytes);
    }

    #[test]
    fn a_uri_backed_image_is_copied_and_sent_without_inline_data() {
        let folder = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let source = folder.path().join("shot.png");
        let bytes = b"png bytes";
        std::fs::write(&source, bytes).unwrap();
        let prepared = prepare(
            &ThreadId("thr_img".into()),
            String::new(),
            vec![Attachment::Image {
                name: "shot.png".into(),
                mime_type: "image/png".into(),
                data: String::new(),
                uri: Some(source.display().to_string()),
                size: bytes.len() as u64,
            }],
            FileSupport {
                images: true,
                embedded: false,
            },
            folder.path(),
            data.path(),
        )
        .unwrap();
        let ContentBlock::Image(image) = &prepared.blocks[0] else {
            panic!("an image attachment");
        };
        assert_eq!(image.data, kg_domain::base64::encode(bytes));
        assert_eq!(image.mime_type, "image/png");
        assert!(
            image
                .uri
                .as_deref()
                .is_some_and(|uri| uri.starts_with("file://"))
        );
        let Attachment::Image {
            data, uri, size, ..
        } = &prepared.stored[0]
        else {
            panic!("a stored image");
        };
        assert!(data.is_empty());
        assert_eq!(*size, bytes.len() as u64);
        let copy = uri.as_deref().expect("the stored image keeps its copy");
        assert_eq!(std::fs::read(copy).unwrap(), bytes);
    }

    #[test]
    fn a_directory_is_refused_before_any_copy_is_made() {
        let folder = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let source = folder.path().join("folder");
        std::fs::create_dir(&source).unwrap();
        let refused = prepare(
            &ThreadId("thr_dir".into()),
            String::new(),
            vec![Attachment::File {
                name: "folder".into(),
                uri: source.display().to_string(),
                mime_type: None,
                size: 0,
            }],
            FileSupport {
                images: true,
                embedded: true,
            },
            folder.path(),
            data.path(),
        );
        assert!(
            refused.is_err_and(|error| error.contains("not a file")),
            "a folder is not a file to copy"
        );
        assert!(
            !data.path().join("attachments").exists(),
            "no attachment folder is left behind"
        );
    }

    #[test]
    fn a_windows_path_becomes_a_file_uri_an_agent_can_open() {
        assert_eq!(
            file_uri(Path::new(r"C:\Users\A B\shot.png")),
            "file:///C:/Users/A%20B/shot.png"
        );
    }

    #[test]
    fn a_unix_path_keeps_one_slash_after_the_scheme() {
        assert_eq!(
            file_uri(Path::new("/Users/me/a b.png")),
            "file:///Users/me/a%20b.png"
        );
    }

    #[test]
    fn a_share_path_keeps_two_slashes_after_the_scheme() {
        assert_eq!(
            file_uri(Path::new(r"\\server\share\a b.png")),
            "file://server/share/a%20b.png"
        );
    }
}

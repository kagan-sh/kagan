//! The content blocks one prompt sends, and the copies the transcript keeps behind it.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use agent_client_protocol::v1::schema::{
    ContentBlock, EmbeddedResource, EmbeddedResourceResource, ImageContent, ResourceLink,
    TextContent, TextResourceContents,
};
use base64::Engine as _;
use kg_domain::{ATTACHMENT_MAX_BYTES, Attachment, ThreadId};

use super::client::FileSupport;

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
        if matches!(attachment, Attachment::Mention { .. }) {
            continue;
        }
        let (name, bytes) = match &attachment {
            Attachment::Mention { .. } => continue,
            Attachment::Image {
                name,
                mime_type,
                data,
                ..
            } => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .map_err(|_| format!("{name} is not valid image data"))?;
                let copy = copy(&folder_dir, at, index, name, &bytes)?;
                blocks.push(ContentBlock::Image(
                    ImageContent::new(
                        base64::engine::general_purpose::STANDARD.encode(&bytes),
                        mime_type.clone(),
                    )
                    .uri(file_uri(&copy)),
                ));
                stored.push(Attachment::Image {
                    name: name.clone(),
                    mime_type: mime_type.clone(),
                    data: data.clone(),
                    uri: Some(copy.display().to_string()),
                });
                continue;
            }
            Attachment::File { name, uri, .. } => {
                let source = resolve(uri, folder);
                let size = std::fs::metadata(&source)
                    .map_err(|error| format!("{name} could not be read: {error}"))?
                    .len();
                if size > ATTACHMENT_MAX_BYTES {
                    return Err(over_limit(name));
                }
                let bytes = std::fs::read(&source)
                    .map_err(|error| format!("{name} could not be read: {error}"))?;
                if bytes.len() as u64 > ATTACHMENT_MAX_BYTES {
                    return Err(over_limit(name));
                }
                (name.clone(), bytes)
            }
        };
        let mime = mime_of(&attachment);
        let copy = copy(&folder_dir, at, index, &name, &bytes)?;
        let uri = file_uri(&copy);
        let block = if let Some(text) = text_of(&bytes).filter(|_| support.embedded) {
            ContentBlock::Resource(EmbeddedResource::new(
                EmbeddedResourceResource::TextResourceContents(
                    TextResourceContents::new(text, uri).mime_type(mime.clone()),
                ),
            ))
        } else {
            let mut link = ResourceLink::new(name.clone(), uri);
            link.mime_type.clone_from(&mime);
            link.size = Some(i64::try_from(bytes.len()).unwrap_or(i64::MAX));
            ContentBlock::ResourceLink(link)
        };
        blocks.push(block);
        stored.push(Attachment::File {
            name,
            uri: copy.display().to_string(),
            mime_type: mime,
            size: bytes.len() as u64,
        });
    }
    Ok(Prepared { blocks, stored })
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

fn copy(dir: &Path, at: u128, index: usize, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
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
    let path = folder.join(name);
    std::fs::write(&path, bytes).map_err(|error| format!("{name} could not be kept: {error}"))?;
    Ok(path)
}

fn text_of(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?;
    let clean = text
        .chars()
        .all(|ch| !ch.is_control() || matches!(ch, '\n' | '\r' | '\t'));
    clean.then_some(text)
}

fn mime_of(attachment: &Attachment) -> Option<String> {
    match attachment {
        Attachment::Mention { .. } => None,
        Attachment::Image { mime_type, .. } => Some(mime_type.clone()),
        Attachment::File { mime_type, .. } => mime_type.clone(),
    }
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
    use super::{copy, file_uri};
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

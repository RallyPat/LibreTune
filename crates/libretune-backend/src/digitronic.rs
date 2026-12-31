//! File operations for the offline DGI editor. Independent of the selected
//! project, the active tune and the serial connection.
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use libretune_core::datalog::stag_osc::{inspect, Recording};
use libretune_core::digitronic::{Settings, MAX_UST};

use crate::{file_io::resolve_user_path, Backend, BackendResult};

#[derive(Clone)]
pub enum Document {
    Backup(Settings),
    Osc(Box<Recording>),
}

fn selected(path: &Path, extension: &str) -> Result<PathBuf, String> {
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(extension))
    {
        return Err(format!("Choose a .{extension} file"));
    }
    resolve_user_path(path.to_str().ok_or("Invalid DGI path")?)
}

impl Backend {
    pub async fn open_digitronic(&self, path: PathBuf) -> BackendResult<Document> {
        tokio::task::spawn_blocking(move || -> Result<Document, String> {
            let osc = path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("osc"));
            let source = selected(&path, if osc { "osc" } else { "ust" })?;
            let file = std::fs::File::open(source).map_err(|e| e.to_string())?;
            if osc {
                return inspect(BufReader::new(file))
                    .map(|summary| Document::Osc(Box::new(summary)))
                    .map_err(|e| e.to_string());
            }
            let mut bytes = Vec::new();
            file.take(MAX_UST as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            Settings::parse(bytes).map(Document::Backup)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(Into::into)
    }

    pub async fn export_digitronic(&self, path: PathBuf, document: Document) -> BackendResult<()> {
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let csv = path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("csv"));
            let target = selected(&path, if csv { "csv" } else { "ust" })?;
            let bytes = match document {
                Document::Backup(s) if s.is_demo() => {
                    return Err("The demo cannot be exported".into())
                }
                Document::Backup(s) if csv => s.export_csv().into_bytes(),
                Document::Backup(s) => {
                    let bytes = s.bytes().to_vec();
                    Settings::parse(bytes.clone())?;
                    bytes
                }
                Document::Osc(s) if csv => s.maps_csv().into_bytes(),
                Document::Osc(_) => return Err("The recording maps need a .csv filename".into()),
            };
            let mut temp = tempfile::NamedTempFile::new_in(
                target.parent().ok_or("Choose a destination folder")?,
            )
            .map_err(|e| e.to_string())?;
            temp.write_all(&bytes).map_err(|e| e.to_string())?;
            temp.as_file().sync_all().map_err(|e| e.to_string())?;
            temp.persist_noclobber(target)
                .map_err(|e| format!("Choose a new file. {}", e.error))?;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn digitronic_is_offline_and_never_overwrites_a_backup() {
        let b = Backend::for_test();
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("input.UST");
        let output = dir.path().join("changed.ust");
        assert!(b
            .export_digitronic(output.clone(), Document::Backup(Settings::demo()))
            .await
            .is_err());
        assert!(!output.exists());
        let mut bytes = vec![0; 700];
        bytes[..12].copy_from_slice(b"\x09StagUstV2\0\x02");
        bytes[27] = 40;
        std::fs::write(&original, &bytes).unwrap();
        let Document::Backup(mut s) = b.open_digitronic(original.clone()).await.unwrap() else {
            panic!()
        };
        s.set(0, 39.0).unwrap();
        assert!(b
            .export_digitronic(original.clone(), Document::Backup(s.clone()))
            .await
            .is_err());
        assert!(b
            .export_digitronic(dir.path().join("bad.ini"), Document::Backup(s.clone()))
            .await
            .is_err());
        b.export_digitronic(output.clone(), Document::Backup(s))
            .await
            .unwrap();
        assert_eq!(std::fs::read(original).unwrap(), bytes);
        bytes[27] = 39;
        assert_eq!(std::fs::read(output).unwrap(), bytes);
        assert!(b.current_tune.lock().await.is_none());
        assert!(b.connection.lock().await.is_none());
    }
}

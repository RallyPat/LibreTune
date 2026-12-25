//! epicEFI's Lua sources, read out of its firmware bundles.
//!
//! epicEFI has no public repository, but each bundle on its firmware page
//! carries the source it was built from: as `firmware/source.zip`, or loose
//! in the older ones. A bundle is over 100 MB, so this reads through
//! [`Seek`] and touches only the few files it wants; what is behind the
//! reader (the web, in the backend) isn't its concern.

use std::io::{Read, Seek};

use zip::ZipArchive;

use crate::lua_source::{SourceDay, LUA_FILES, LUA_FILES_NEEDED, SENSOR_FILE};

/// The largest source file to read; they are under 50 KB.
const FILE_MAX: u64 = 2 * 1024 * 1024;

/// The bundle of `day` in the firmware page's list of files: the one for
/// `day`'s board, else any (the boards share the source).
pub fn bundle_of<'a>(list: &'a [String], day: &SourceDay) -> Option<&'a str> {
    let before = format!("{}/epicefi_bundle_", day.date);
    // It goes in a URL.
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
    let mut of_day = list.iter().filter_map(|path| {
        let board = path.strip_prefix(&before)?.strip_suffix(".zip")?;
        (!board.is_empty() && board.bytes().all(plain)).then_some((board, path.as_str()))
    });
    let first = of_day.next()?;
    std::iter::once(first)
        .chain(of_day)
        .find(|(board, _)| *board == day.board)
        .or(Some(first))
        .map(|(_, path)| path)
}

/// The contents of the [`LUA_FILES`] there are, and of [`SENSOR_FILE`].
pub fn read_bundle<R: Read + Seek>(bundle: R) -> Result<(Vec<String>, String), String> {
    let failed = |e: zip::result::ZipError| e.to_string();
    let mut bundle = ZipArchive::new(bundle).map_err(failed)?;
    if let Some(files) = read_sources(&mut bundle)? {
        return Ok(files);
    }
    let packed = index_of(&bundle, "firmware/source.zip").ok_or("the bundle has no source")?;
    // It is stored as it is, so its files can be read without the rest.
    let packed = bundle.by_index_seek(packed).map_err(failed)?;
    let mut packed = ZipArchive::new(packed).map_err(failed)?;
    read_sources(&mut packed)?.ok_or_else(|| "a source file isn't where it was".into())
}

/// Where the file whose path ends in `path` is.
fn index_of<R: Read + Seek>(archive: &ZipArchive<R>, path: &str) -> Option<usize> {
    (0..archive.len()).find(|&i| {
        archive
            .name_for_index(i)
            .and_then(Result::ok)
            .and_then(|name| {
                name.strip_suffix(path)
                    .map(|b| b.is_empty() || b.ends_with('/'))
            })
            .unwrap_or(false)
    })
}

/// `None` when the files every version has aren't all there.
fn read_sources<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<Option<(Vec<String>, String)>, String> {
    let found = LUA_FILES.map(|path| index_of(archive, path));
    let sensors = index_of(archive, SENSOR_FILE);
    let (true, Some(sensors)) = (
        found[..LUA_FILES_NEEDED].iter().all(Option::is_some),
        sensors,
    ) else {
        return Ok(None);
    };
    let mut read = |index: usize| -> Result<String, String> {
        let file = archive.by_index(index).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.take(FILE_MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > FILE_MAX {
            return Err("a source file is too long".into());
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    let lua = found
        .into_iter()
        .flatten()
        .map(&mut read)
        .collect::<Result<_, _>>()?;
    Ok(Some((lua, read(sensors)?)))
}

#[cfg(test)]
mod tests {
    use super::{bundle_of, read_bundle};
    use crate::lua_source::{SourceDay, LUA_FILES, SENSOR_FILE};
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    fn zip(files: &[(String, Vec<u8>)], method: zip::CompressionMethod) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            let options = SimpleFileOptions::default().compression_method(method);
            out.start_file(name.as_str(), options).unwrap();
            out.write_all(bytes).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    /// The sources every version has, each saying its own path.
    fn sources(folder: &str) -> Vec<(String, Vec<u8>)> {
        LUA_FILES[..3]
            .iter()
            .chain([&SENSOR_FILE])
            .map(|p| (format!("{folder}{p}"), p.as_bytes().to_vec()))
            .collect()
    }

    fn check(bundle: Vec<u8>) {
        let (lua, sensors) = read_bundle(Cursor::new(bundle)).unwrap();
        assert_eq!(lua, LUA_FILES[..3]);
        assert_eq!(sensors, SENSOR_FILE);
    }

    #[test]
    fn the_source_is_found_packed_or_loose() {
        use zip::CompressionMethod::{Deflated, Stored};
        let packed = zip(&sources(""), Deflated);
        check(zip(
            &[("epicefi.snapshot.x/firmware/source.zip".into(), packed)],
            Stored,
        ));
        check(zip(&sources("epicefi.snapshot.x/firmware/"), Deflated));
    }

    #[test]
    fn a_bundle_without_all_of_it_is_an_error() {
        use zip::CompressionMethod::Stored;
        let fails = |bytes: Vec<u8>| read_bundle(Cursor::new(bytes)).unwrap_err();
        assert!(!fails(b"not a zip".to_vec()).is_empty());
        let ini = [("a/epicefi.ini".to_string(), vec![1])];
        assert_eq!(fails(zip(&ini, Stored)), "the bundle has no source");
        let short = zip(&sources("")[1..], Stored);
        let bundle = zip(&[("a/firmware/source.zip".into(), short)], Stored);
        assert_eq!(fails(bundle), "a source file isn't where it was");
    }

    #[test]
    fn the_bundle_is_the_days_and_the_boards_when_there_is_one() {
        let list = [
            "latest/2026-12-25-epicefi_bundle_uaefi.zip",
            "2026-12-25/BUILD-INFO.txt",
            "2026-12-25/epicefi_bundle_../../x.zip",
            "2026-12-25/epicefi_bundle_mre_f4.zip",
            "2026-12-25/epicefi_bundle_uaefi.zip",
            "2026-08-03/rusefi_bundle_uaefi.zip",
        ]
        .map(str::to_string);
        let of = |signature: &str| bundle_of(&list, &SourceDay::read(signature).unwrap());
        assert_eq!(
            of("epicEFI master.2026.12.25.uaefi.1"),
            Some("2026-12-25/epicefi_bundle_uaefi.zip")
        );
        assert_eq!(
            of("epicEFI master.2026.12.25.epicECUv1.1"),
            Some("2026-12-25/epicefi_bundle_mre_f4.zip"),
            "another board's"
        );
        assert_eq!(of("epicEFI master.2026.12.24.uaefi.1"), None);
        assert_eq!(of("epicEFI master.2026.08.03.uaefi.1"), None);
    }
}

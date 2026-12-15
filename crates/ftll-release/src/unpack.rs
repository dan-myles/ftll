//! Unpacking a verified asset. Blocking: call from `spawn_blocking`.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::Error;

/// Writes the `ftll` at the root of the gzipped tar `archive` to `dest`, executable. Nothing else
/// in the archive is written anywhere.
pub fn unpack_binary(archive: &Path, dest: &Path) -> Result<(), Error> {
    let file = std::fs::File::open(archive)?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in tar.entries().map_err(|error| Error::Unpack(error.to_string()))? {
        let entry = entry.map_err(|error| Error::Unpack(error.to_string()))?;
        let path = entry.path().map_err(|error| Error::Unpack(error.to_string()))?;
        let at_root = path
            .components()
            .filter(|part| !matches!(part, std::path::Component::CurDir))
            .collect::<Vec<_>>();
        if at_root.len() != 1 || at_root[0].as_os_str() != "ftll" || !entry.header().entry_type().is_file() {
            continue;
        }
        let staged = dest.with_extension("unpacking");
        let mut out = std::fs::File::create(&staged)?;
        let copied = std::io::copy(&mut entry.take(crate::source::MAX_ASSET), &mut out);
        let finish = copied.and_then(|_| out.sync_all()).and_then(|()| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
            }
            std::fs::rename(&staged, dest)
        });
        if let Err(error) = finish {
            let _ = std::fs::remove_file(&staged);
            return Err(error.into());
        }
        return Ok(());
    }
    Err(Error::Unpack(format!("{} holds no ftll", archive.display())))
}

/// Unpacks the zipped app `zip` into the empty folder `into` (macOS, with `ditto`) and returns the
/// `.app` inside.
pub fn unpack_app(zip: &Path, into: &Path) -> Result<PathBuf, Error> {
    if !cfg!(target_os = "macos") {
        return Err(Error::Unpack("only macOS unpacks the app".into()));
    }
    std::fs::create_dir_all(into)?;
    let status = std::process::Command::new("ditto")
        .args(["-x", "-k"])
        .arg(zip)
        .arg(into)
        .status()?;
    if !status.success() {
        return Err(Error::Unpack("ditto couldn't unpack the app".into()));
    }
    std::fs::read_dir(into)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .ok_or_else(|| Error::Unpack("the zip holds no app".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_root_ftll_comes_out_of_an_archive() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("ftll.tar.gz");
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            std::fs::File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        ));
        for (path, body) in [
            ("../evil", b"no".as_slice()),
            ("nested/ftll", b"no"),
            ("ftll", b"yes"),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            header.set_entry_type(tar::EntryType::Regular);
            // `append_data` refuses `..`; write the raw name as a hostile archive would.
            header.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
            header.set_cksum();
            builder.append(&header, body).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
        let dest = dir.path().join("out");
        unpack_binary(&archive, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"yes");
        assert!(!dir.path().parent().unwrap().join("evil").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
    }
}

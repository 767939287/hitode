//! Streaming archive and path policy for the one-time Android migration.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 8] = b"HTMIGR01";
const MAX_INDEX: usize = 8 * 1024 * 1024;
const MAX_FILES: usize = 100_000;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Index {
    pub source_root: PathBuf,
    pub files: Vec<Entry>,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl Index {
    pub(crate) fn payload_bytes(&self) -> io::Result<u64> {
        if self.files.len() > MAX_FILES {
            return Err(invalid("too many migration files"));
        }
        let parts: Vec<_> = self
            .source_root
            .iter()
            .map(|p| p.to_str().unwrap_or(""))
            .collect();
        let valid_root = matches!(
            parts.as_slice(),
            ["/", "data", "data", "org.hitode.launcher", "files"]
                | ["/", "data", "user", _, "org.hitode.launcher", "files"]
                | [
                    "/",
                    "mnt",
                    "expand",
                    _,
                    "user",
                    _,
                    "org.hitode.launcher",
                    "files"
                ]
        );
        if !valid_root
            || self
                .source_root
                .components()
                .any(|c| c == Component::ParentDir)
        {
            return Err(invalid("invalid old application data root"));
        }
        validate_index(
            self.files
                .iter()
                .map(|file| (file.name.as_str(), file.size)),
        )
        .map_err(invalid)
    }
}

/// Enumerate only supported application data. Never follow links or include
/// generated save journals. An unfinished save transaction requires recovery
/// by the source app before the snapshot can be exported.
pub(crate) fn collect_index(source_root: &Path) -> io::Result<Index> {
    const ROOTS: &[&str] = &[
        "library.json",
        "gamepad.json",
        "imports",
        "installed",
        "files",
        "covers",
        "games",
        "saves",
        "save-store",
    ];
    fn visit(root: &Path, name: &str, files: &mut Vec<Entry>) -> io::Result<()> {
        if name.len() > 4096 || name.contains(['\\', ':', '\0']) {
            return Err(invalid("unsupported source file name"));
        }
        let path = root.join(name);
        let metadata = fs::symlink_metadata(&path)?;
        if name.starts_with("games/") && name.ends_with("/pending-save-tx.json") {
            return Err(invalid(
                "finish the pending save transaction before exporting",
            ));
        }
        if metadata.is_file() && payload_path(name).is_some() {
            if files.len() == MAX_FILES {
                return Err(invalid("too many migration files"));
            }
            files.push(Entry {
                name: name.into(),
                size: metadata.len(),
            });
        } else if metadata.is_dir() {
            let depth = name.split('/').count();
            let scope = name.split('/').next().unwrap_or_default();
            if (scope == "covers" && depth > 1) || (scope == "games" && depth > 2) {
                return Ok(());
            }
            if depth > 128 {
                return Err(invalid("migration source directory is too deep"));
            }
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                let basename = entry.file_name();
                let basename = basename
                    .to_str()
                    .ok_or_else(|| invalid("non-UTF-8 migration path"))?;
                if !basename.starts_with('.') {
                    visit(root, &format!("{name}/{basename}"), files)?;
                }
            }
        } else if metadata.is_symlink() && payload_path(name).is_some() {
            return Err(invalid("symbolic link in migration source"));
        }
        Ok(())
    }
    let mut files = Vec::new();
    for name in ROOTS {
        match fs::symlink_metadata(source_root.join(name)) {
            Ok(metadata) if metadata.is_symlink() => {
                return Err(invalid("symbolic migration root"));
            }
            Ok(_) => visit(source_root, name, &mut files)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
    }
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    validate_index(files.iter().map(|file| (file.name.as_str(), file.size))).map_err(invalid)?;
    Ok(Index {
        source_root: source_root.to_owned(),
        files,
    })
}

/// Read and check the bounded index before staging any payload.
pub(crate) fn read_index(input: &mut impl Read) -> io::Result<Index> {
    let mut magic = [0; 8];
    let mut len = [0; 4];
    input.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(invalid("unsupported migration format"));
    }
    input.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len == 0 || len > MAX_INDEX {
        return Err(invalid("invalid migration index length"));
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    check_digest(input, Sha256::digest(&bytes).into())?;
    let index: Index = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    index.payload_bytes()?;
    Ok(index)
}

pub(crate) fn open_source(root: &Path, name: &str) -> io::Result<File> {
    let mut path = root.to_owned();
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let metadata = fs::symlink_metadata(&path)?;
        if if parts.peek().is_some() {
            !metadata.is_dir()
        } else {
            !metadata.is_file()
        } {
            return Err(invalid("non-regular migration source"));
        }
    }
    File::open(path)
}

/// The caller selects regular sources and writes into an unpublished export.
pub(crate) fn write_archive<R: Read>(
    index: &Index,
    output: &mut impl Write,
    mut open: impl FnMut(&Entry) -> io::Result<R>,
) -> io::Result<()> {
    index.payload_bytes()?;
    let bytes = serde_json::to_vec(index).map_err(io::Error::other)?;
    if bytes.len() > MAX_INDEX {
        return Err(invalid("migration index too large"));
    }
    output.write_all(MAGIC)?;
    output.write_all(&(bytes.len() as u32).to_le_bytes())?;
    output.write_all(&bytes)?;
    output.write_all(&Sha256::digest(&bytes))?;
    for entry in &index.files {
        let mut input = open(entry)?;
        let digest = copy_payload(&mut input, output, entry.size)?;
        if input.read(&mut [0])? != 0 {
            return Err(invalid("migration source exceeds declared size"));
        }
        output.write_all(&digest)?;
    }
    output.flush()
}

/// Stage under a fresh private directory, never under a live data directory.
/// The caller handles publication separately. A failed transfer discards only
/// the staging directory created by this call.
pub(crate) fn stage_archive(index: &Index, input: &mut impl Read, stage: &Path) -> io::Result<()> {
    index.payload_bytes()?;
    fs::create_dir(stage)?;
    if let Err(error) = unpack(index, input, stage) {
        if let Err(cleanup) = fs::remove_dir_all(stage) {
            return Err(io::Error::new(
                error.kind(),
                format!("{error}; failed to discard migration staging: {cleanup}"),
            ));
        }
        return Err(error);
    }
    Ok(())
}

fn unpack(index: &Index, input: &mut impl Read, stage: &Path) -> io::Result<()> {
    for entry in &index.files {
        let path = stage.join(&entry.name);
        fs::create_dir_all(path.parent().expect("validated entry has a parent"))?;
        let mut output = File::create_new(path)?;
        let digest = copy_payload(input, &mut output, entry.size)?;
        check_digest(input, digest)?;
        output.sync_all()?;
    }
    if input.read(&mut [0])? != 0 {
        return Err(invalid("unexpected data after migration payload"));
    }
    Ok(())
}

fn check_digest(input: &mut impl Read, actual: [u8; 32]) -> io::Result<()> {
    let mut expected = [0; 32];
    input.read_exact(&mut expected)?;
    if actual != expected {
        return Err(invalid("migration checksum mismatch"));
    }
    Ok(())
}

/// Top-level payload entries explicitly supported by the transfer format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PayloadPath {
    Metadata,
    ManagedFiles,
    SaveData,
    Cover,
}

/// Copy one indexed payload without loading a game file into memory. `output`
/// must be a staging file and must not be published until the import verifies.
pub(crate) fn copy_payload(
    input: &mut impl Read,
    output: &mut impl Write,
    size: u64,
) -> io::Result<[u8; 32]> {
    let mut remaining = size;
    let mut digest = Sha256::new();
    let mut buf = [0; 64 * 1024];
    while remaining > 0 {
        let len = remaining.min(buf.len() as u64) as usize;
        input.read_exact(&mut buf[..len])?;
        output.write_all(&buf[..len])?;
        digest.update(&buf[..len]);
        remaining -= len as u64;
    }
    Ok(digest.finalize().into())
}

/// Validate the whole file index before opening any output file. The returned
/// size is the total uncompressed payload, for the import space check.
pub(crate) fn validate_index<'a>(
    files: impl IntoIterator<Item = (&'a str, u64)>,
) -> Result<u64, &'static str> {
    let mut names = BTreeSet::new();
    let mut total = 0u64;
    for (name, bytes) in files {
        if payload_path(name).is_none() {
            return Err("unsupported migration payload path");
        }
        if !names.insert(name) {
            return Err("duplicate migration payload path");
        }
        total = total.checked_add(bytes).ok_or("migration size overflow")?;
    }
    if !names.contains("library.json") {
        return Err("migration package has no library");
    }
    for name in &names {
        for (i, _) in name.match_indices('/') {
            if names.contains(&name[..i]) {
                return Err("migration file conflicts with a directory");
            }
        }
    }
    Ok(total)
}

/// Returns the category of a portable file path, not a host path. Callers
/// must separately reject symlinks and other non-regular files while walking.
pub(crate) fn payload_path(name: &str) -> Option<PayloadPath> {
    if name.len() > 4096 || name.contains(['\\', ':', '\0']) {
        return None;
    }
    let mut parts = name.split('/');
    let root = parts.next()?;
    let rest: Vec<_> = parts.collect();
    if rest
        .iter()
        .any(|part| part.is_empty() || part.starts_with('.'))
    {
        return None;
    }
    match (root, rest.as_slice()) {
        ("library.json" | "gamepad.json" | "tablet-migration-prefs.json", []) => {
            Some(PayloadPath::Metadata)
        }
        ("imports" | "installed" | "files", [_, ..]) => Some(PayloadPath::ManagedFiles),
        ("covers", [_]) => Some(PayloadPath::Cover),
        (
            "games",
            [
                _,
                "save-sets.json" | "save-profile.json" | "physical-slots.json",
            ],
        ) => Some(PayloadPath::SaveData),
        ("saves" | "save-store", [_, ..]) if !rest.contains(&"pending-save-tx.json") => {
            Some(PayloadPath::SaveData)
        }
        _ => None,
    }
}

/// Relocate a managed library reference without doing string-prefix
/// replacement. External references are retained for reauthorization.
/// `source_root` must come from the validated archive's source identity.
pub(crate) fn relocate_library_path(
    path: &Path,
    source_root: &Path,
    target_root: &Path,
) -> Result<PathBuf, &'static str> {
    fn clean_absolute(path: &Path) -> bool {
        path.is_absolute()
            && path
                .components()
                .all(|part| matches!(part, Component::RootDir | Component::Normal(_)))
    }
    if ![path, source_root, target_root]
        .into_iter()
        .all(clean_absolute)
    {
        return Err("invalid absolute library path");
    }
    let source_alias = source_root
        .strip_prefix("/data/user/0")
        .ok()
        .map(|suffix| Path::new("/data/data").join(suffix))
        .or_else(|| {
            source_root
                .strip_prefix("/data/data")
                .ok()
                .map(|suffix| Path::new("/data/user/0").join(suffix))
        });
    let relative = path.strip_prefix(source_root).ok().or_else(|| {
        source_alias
            .as_ref()
            .and_then(|alias| path.strip_prefix(alias).ok())
    });
    let Some(relative) = relative else {
        if path.starts_with("/data") || path.starts_with("/mnt/expand") {
            return Err("unrecognized app-private library path");
        }
        return Ok(path.to_owned());
    };
    if relative.to_str().and_then(payload_path) != Some(PayloadPath::ManagedFiles) {
        return Err("library path does not point to migrated game files");
    }
    Ok(target_root.join(relative))
}

/// Rewrite only the library's known host-path fields, keeping IDs, play
/// history, and settings references unchanged. Use on staged data only.
pub(crate) fn relocate_library(
    library: &mut serde_json::Value,
    source_root: &Path,
    target_root: &Path,
) -> io::Result<()> {
    let games = library
        .get_mut("games")
        .and_then(serde_json::Value::as_array_mut)
        .ok_or_else(|| invalid("migration library has no game list"))?;
    let mut ids = BTreeSet::new();
    for game in games {
        let game = game
            .as_object_mut()
            .ok_or_else(|| invalid("invalid library game"))?;
        let id = game
            .get("id")
            .and_then(serde_json::Value::as_str)
            .filter(|id| {
                !id.is_empty()
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
            .ok_or_else(|| invalid("invalid migration game ID"))?;
        if !ids.insert(id.to_owned()) {
            return Err(invalid("duplicate migration game ID"));
        }
        let exe = game
            .get("exe")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| invalid("missing game executable"))?;
        if exe.is_empty()
            || exe.contains(['\\', ':', '\0'])
            || !Path::new(exe)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(invalid("invalid relative game executable"));
        }
        for field in ["folder", "programFiles"] {
            let value = game.get_mut(field);
            if field == "programFiles" && value.as_ref().is_none_or(|v| v.is_null()) {
                continue;
            }
            let value = value.ok_or_else(|| invalid("missing game folder"))?;
            let path = value
                .as_str()
                .ok_or_else(|| invalid("invalid game folder"))?;
            let relocated = relocate_library_path(Path::new(path), source_root, target_root)
                .map_err(invalid)?;
            *value = serde_json::to_value(relocated).map_err(io::Error::other)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_relocation_preserves_ids_and_play_history() {
        let from = Path::new("/data/user/0/org.hitode.launcher/files");
        let to = Path::new("/data/user/0/org.hitode.launcher.tablet/files");
        let mut library = serde_json::json!({"games":[{
            "id":"game-a", "folder":from.join("imports/a"), "favorite":true, "exe":"game.exe",
            "programFiles":from.join("installed/a"), "sessions":[{"seconds":11}]
        }]});
        relocate_library(&mut library, from, to).unwrap();
        assert_eq!(
            library["games"][0]["folder"],
            serde_json::json!(to.join("imports/a"))
        );
        assert_eq!(
            library["games"][0]["programFiles"],
            serde_json::json!(to.join("installed/a"))
        );
        assert_eq!(library["games"][0]["id"], "game-a");
        assert_eq!(library["games"][0]["sessions"][0]["seconds"], 11);
    }

    #[test]
    fn collection_uses_allowlist_and_skips_generated_data() {
        let dir =
            std::env::temp_dir().join(format!("hitode-migration-index-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for path in [
            "library.json",
            "imports/id/game.exe",
            "imports/.staging/tmp",
            "games/id/save-sets.json",
            "games/id/debug/log",
            "network/config.json",
            "covers/upscaled/a.jpg",
        ] {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"fixture").unwrap();
        }
        let index = collect_index(&dir).unwrap();
        assert_eq!(
            index
                .files
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>(),
            [
                "games/id/save-sets.json",
                "imports/id/game.exe",
                "library.json"
            ]
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                dir.join("network/config.json"),
                dir.join("imports/id/link"),
            )
            .unwrap();
            assert!(collect_index(&dir).is_err());
            assert!(open_source(&dir, "imports/id/link").is_err());
            fs::remove_file(dir.join("imports/id/link")).unwrap();
        }
        fs::write(dir.join("games/id/pending-save-tx.json"), b"fixture").unwrap();
        assert!(
            collect_index(&dir)
                .unwrap_err()
                .to_string()
                .contains("pending save transaction")
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn archive_round_trip_and_detects_corruption_before_publication() {
        let dir =
            std::env::temp_dir().join(format!("hitode-migration-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let index = Index {
            source_root: PathBuf::from("/data/user/0/org.hitode.launcher/files"),
            files: vec![Entry {
                name: "library.json".into(),
                size: 2,
            }],
        };
        let mut archive = Vec::new();
        write_archive(&index, &mut archive, |_| Ok(&b"{}"[..])).unwrap();
        let mut input = archive.as_slice();
        let parsed = read_index(&mut input).unwrap();
        assert_eq!(parsed.payload_bytes().unwrap(), 2);
        let stage = dir.join("good");
        stage_archive(&parsed, &mut input, &stage).unwrap();
        assert_eq!(fs::read(stage.join("library.json")).unwrap(), b"{}");
        let last = archive.len() - 1;
        archive[last] ^= 1;
        let mut input = archive.as_slice();
        let parsed = read_index(&mut input).unwrap();
        let bad_stage = dir.join("bad");
        assert!(stage_archive(&parsed, &mut input, &bad_stage).is_err());
        assert!(!bad_stage.exists());
        assert!(stage_archive(&parsed, &mut input, &stage).is_err());
        assert_eq!(fs::read(stage.join("library.json")).unwrap(), b"{}");
        archive[12] ^= 1;
        assert!(read_index(&mut archive.as_slice()).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn copy_stays_within_declared_size_and_rejects_truncation() {
        let mut input = &b"firstnext"[..];
        let mut staged = Vec::new();
        copy_payload(&mut input, &mut staged, 5).unwrap();
        assert_eq!(staged, b"first");
        assert_eq!(input, b"next");
        assert_eq!(
            copy_payload(&mut input, &mut staged, 5).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    #[test]
    fn index_checks_size_duplicates_and_file_directory_conflicts() {
        assert_eq!(
            validate_index([("library.json", 32), ("imports/id/game.exe", 1 << 32)]),
            Ok((1 << 32) + 32)
        );
        assert!(validate_index([("gamepad.json", 10)]).is_err());
        assert!(validate_index([("library.json", 1), ("library.json", 2)]).is_err());
        assert!(
            validate_index([
                ("library.json", 1),
                ("imports/id", 2),
                ("imports/id/game.exe", 3)
            ])
            .is_err()
        );
        assert!(validate_index([("library.json", 1), ("imports/id/game.exe", u64::MAX)]).is_err());
    }

    #[test]
    fn allowlist_keeps_payloads_and_rejects_other_roots() {
        assert_eq!(payload_path("library.json"), Some(PayloadPath::Metadata));
        assert_eq!(payload_path("covers/a.jpg"), Some(PayloadPath::Cover));
        assert_eq!(
            payload_path("imports/id/game.exe"),
            Some(PayloadPath::ManagedFiles)
        );
        assert_eq!(
            payload_path("save-store/blobs/abc"),
            Some(PayloadPath::SaveData)
        );
        assert_eq!(
            payload_path("games/id/save-sets.json"),
            Some(PayloadPath::SaveData)
        );
        for path in [
            "runtime/wine",
            "network/config.json",
            "credentials.json",
            "app_webview/Default/Local Storage/a",
            "covers/upscaled/x",
            "saves/id/pending-save-tx.json",
            "games/id/debug/log",
            "games/id/pending-save-tx.json",
            "imports/.staging/x",
            "library.json/x",
        ] {
            assert_eq!(payload_path(path), None, "{path}");
        }
    }

    #[test]
    fn rejects_archive_paths_with_ambiguous_or_escaping_components() {
        for path in [
            "/imports/id",
            "imports//id",
            "imports/id/",
            "imports/../x",
            "imports/./x",
            "imports/a\\b",
            "imports/C:x",
            "imports/x\0y",
        ] {
            assert_eq!(payload_path(path), None, "{path:?}");
        }
    }

    #[test]
    fn relocates_real_private_paths_and_preserves_external_references() {
        let from = Path::new("/data/user/0/org.hitode.launcher/files");
        let to = Path::new("/data/user/0/org.hitode.launcher.tablet/files");
        for old in [
            from.to_owned(),
            PathBuf::from("/data/data/org.hitode.launcher/files"),
        ] {
            assert_eq!(
                relocate_library_path(&old.join("imports/a"), from, to),
                Ok(to.join("imports/a"))
            );
        }
        let external = Path::new("/storage/1234-ABCD/games/a");
        assert_eq!(
            relocate_library_path(external, from, to),
            Ok(external.to_owned())
        );
        for path in [
            from.join("imports/../cache"),
            from.join("wine/drive_c"),
            PathBuf::from("/data/user/0/org.hitode.launcher.other/files/imports/a"),
        ] {
            assert!(relocate_library_path(&path, from, to).is_err());
        }
    }
}

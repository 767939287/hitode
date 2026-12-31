//! Temporary Android-only migration commands.
use crate::{
    game_storage::{Activity, worker},
    tablet_migration as archive,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_storage::StorageExt;

const PREFS: &str = "tablet-migration-prefs.json";
const STAGE: &str = ".tablet-migration-ready";
const KEYS: &[&str] = &["adv-launcher.prefs", "adv-launcher.game-settings"];
type Reply<T> = Result<T, String>;

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
pub(crate) fn migration_role() -> &'static str {
    env!("HITODE_MIGRATION_ROLE", "set by build.rs")
}

fn settings(value: serde_json::Value) -> io::Result<serde_json::Value> {
    let map = value
        .as_object()
        .ok_or_else(|| io::Error::other("Invalid settings"))?;
    if map
        .iter()
        .any(|(key, val)| !KEYS.contains(&key.as_str()) || !val.is_object())
    {
        return Err(io::Error::other("Invalid migration settings"));
    }
    Ok(value)
}

fn root(app: &AppHandle) -> Reply<PathBuf> {
    app.path().app_data_dir().map_err(error)
}

fn temp(app: &AppHandle, name: &str) -> Reply<PathBuf> {
    let dir = app.path().app_cache_dir().map_err(error)?;
    fs::create_dir_all(&dir).map_err(error)?;
    Ok(dir.join(name))
}

fn require_space(path: &Path, bytes: u64) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let path = CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path is NUL-terminated and stat points to writable storage.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful statvfs initializes the struct.
    let stat = unsafe { stat.assume_init() };
    #[allow(clippy::unnecessary_cast)]
    let available = (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64);
    if available < bytes.saturating_add(16 * 1024 * 1024) {
        return Err(io::Error::other("Not enough free storage for migration"));
    }
    Ok(())
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut file = fs::File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[tauri::command]
pub(crate) async fn migration_export_size(app: AppHandle) -> Reply<u64> {
    if migration_role() != "export" {
        return Err("Not the migration exporter".into());
    }
    let _lease = app.state::<Activity>().acquire()?;
    let root = root(&app)?;
    worker(move || archive::collect_index(&root)?.payload_bytes()).await
}

#[tauri::command]
pub(crate) async fn migration_export(
    app: AppHandle,
    preferences: serde_json::Value,
) -> Reply<bool> {
    if migration_role() != "export" {
        return Err("Not the migration exporter".into());
    }
    let _lease = app.state::<Activity>().acquire()?;
    let data = root(&app)?;
    let path = temp(&app, &format!("hitode-transfer-{}.htmigration", nonce()))?;
    let work = path.clone();
    worker(move || {
        let prefs = serde_json::to_vec(&settings(preferences)?)?;
        if prefs.len() > 8 * 1024 * 1024 {
            return Err(io::Error::other("Settings too large"));
        }
        let mut index = archive::collect_index(&data)?;
        if index.files.iter().any(|entry| entry.name == PREFS) {
            return Err(io::Error::other(
                "Unexpected migration preferences on the old app",
            ));
        }
        index.files.push(archive::Entry {
            name: PREFS.into(),
            size: prefs.len() as u64,
        });
        require_space(work.parent().unwrap(), index.payload_bytes()?)?;
        let result = (|| {
            let mut out = fs::File::create_new(&work)?;
            archive::write_archive(&index, &mut out, |entry| -> io::Result<Box<dyn io::Read>> {
                if entry.name == PREFS {
                    Ok(Box::new(io::Cursor::new(&prefs)))
                } else {
                    Ok(Box::new(archive::open_source(&data, &entry.name)?))
                }
            })?;
            out.sync_all()
        })();
        if result
            .as_ref()
            .is_err_and(|e| e.kind() != io::ErrorKind::AlreadyExists)
        {
            let _ = fs::remove_file(work);
        }
        result
    })
    .await?;
    let result = app.storage().save_file(&path, "Hitode.htmigration").await;
    let _ = fs::remove_file(path);
    result.map(|value| value.is_some())
}

fn nonce() -> u128 {
    std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0, |time| time.as_nanos())
}

fn destinations(index: &archive::Index, root: &Path) -> io::Result<()> {
    for entry in &index.files {
        let mut path = root.to_owned();
        let mut parts = entry.name.split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            match fs::symlink_metadata(&path) {
                Ok(meta) if parts.peek().is_some() && meta.is_dir() => (),
                Ok(_) => {
                    return Err(io::Error::other(format!(
                        "Existing data conflicts with {}. Nothing was overwritten.",
                        entry.name
                    )));
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                Err(e) => return Err(e),
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn migration_import(app: AppHandle) -> Reply<Option<u64>> {
    if migration_role() != "import" {
        return Err("Not the migration importer".into());
    }
    let _lease = app.state::<Activity>().acquire()?;
    let data = root(&app)?;
    let inbox = temp(&app, &format!("tablet-migration-inbox-{}", nonce()))?;
    fs::create_dir(&inbox).map_err(error)?;
    let picked = app
        .storage()
        .pick_file_filtered(&inbox, &["htmigration"], &["htmigration"])
        .await;
    let result = match picked {
        Ok(picked) => match picked.path {
            Some(path) => {
                worker(move || {
                    let mut input = std::io::BufReader::new(fs::File::open(path)?);
                    let index = archive::read_index(&mut input)?;
                    let bytes = index.payload_bytes()?;
                    destinations(&index, &data)?;
                    require_space(&data, bytes)?;
                    let stage = data.join(STAGE);
                    archive::stage_archive(&index, &mut input, &stage)?;
                    let validate = (|| -> io::Result<()> {
                        let library_path = stage.join("library.json");
                        let mut library = read_json(&library_path, 64 * 1024 * 1024)?;
                        archive::relocate_library(&mut library, &index.source_root, &data)?;
                        let _: crate::library::Library = serde_json::from_value(library.clone())?;
                        if stage.join(PREFS).exists() {
                            settings(read_json(&stage.join(PREFS), 8 * 1024 * 1024)?)?;
                        }
                        let rewritten = stage.join("library-rewritten.json");
                        write_synced(&rewritten, &serde_json::to_vec(&library)?)?;
                        fs::rename(rewritten, library_path)?;
                        let marker = stage.join("index-writing.json");
                        write_synced(&marker, &serde_json::to_vec(&index)?)?;
                        fs::rename(marker, stage.join("index.json"))?;
                        Ok(())
                    })();
                    if validate.is_err() {
                        let _ = fs::remove_dir_all(stage);
                    }
                    validate.map(|()| Some(bytes))
                })
                .await
            }
            None => Ok(None),
        },
        Err(e) => Err(e),
    };
    let _ = fs::remove_dir_all(inbox);
    result
}

fn read_json(path: &Path, limit: u64) -> io::Result<serde_json::Value> {
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("Migration metadata too large"));
    }
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

/// Apply before the library is opened. Hard links are no-replace and allow
/// the same transaction to resume after interruption without overwriting data.
pub(crate) fn apply_ready(root: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let stage = root.join(STAGE);
    if !stage.join("index.json").is_file() {
        if fs::symlink_metadata(&stage).is_ok_and(|meta| meta.is_dir()) {
            fs::remove_dir_all(stage)?;
        }
        return Ok(());
    }
    let index: archive::Index =
        serde_json::from_value(read_json(&stage.join("index.json"), 8 * 1024 * 1024)?)?;
    index.payload_bytes()?;
    let mut files: Vec<_> = index.files.iter().collect();
    files.sort_by_key(|entry| entry.name == "library.json");
    // Preflight conflicts before publishing any entry, including before retry.
    for entry in &files {
        let to = root.join(&entry.name);
        let from = stage.join(&entry.name);
        let source = fs::symlink_metadata(from)?;
        if !source.is_file() {
            return Err(io::Error::other("Invalid staging entry"));
        }
        match fs::symlink_metadata(&to) {
            Ok(current)
                if current.is_file()
                    && (source.dev(), source.ino()) == (current.dev(), current.ino()) =>
            {
                ()
            }
            Ok(_) => return Err(io::Error::other("Existing data conflicts with migration")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        let mut parent = to.parent();
        while let Some(path) = parent.filter(|path| *path != root) {
            if let Ok(meta) = fs::symlink_metadata(path) {
                if !meta.is_dir() {
                    return Err(io::Error::other("Invalid migration destination"));
                }
            }
            parent = path.parent();
        }
    }
    for entry in files {
        let to = root.join(&entry.name);
        if !to.exists() {
            fs::create_dir_all(to.parent().unwrap())?;
            fs::hard_link(stage.join(&entry.name), to)?;
        }
    }
    let done = root.join(format!(".tablet-migration-applied-{}", nonce()));
    fs::rename(&stage, &done)?;
    let _ = fs::remove_dir_all(done);
    Ok(())
}

#[tauri::command]
pub(crate) fn migration_preferences(app: AppHandle) -> Reply<Option<serde_json::Value>> {
    if migration_role() != "import" {
        return Ok(None);
    }
    let path = root(&app)?.join(PREFS);
    if !path.exists() {
        return Ok(None);
    }
    settings(read_json(&path, 8 * 1024 * 1024).map_err(error)?)
        .map(Some)
        .map_err(error)
}

#[tauri::command]
pub(crate) fn migration_ack_preferences(app: AppHandle) -> Reply<()> {
    if migration_role() != "import" {
        return Err("Not the migration importer".into());
    }
    fs::remove_file(root(&app)?.join(PREFS)).map_err(error)
}

#[tauri::command]
pub(crate) fn migration_exit(app: AppHandle) -> Reply<()> {
    if migration_role() != "import" || !root(&app)?.join(STAGE).join("index.json").is_file() {
        return Err("No staged migration".into());
    }
    let _lease = app.state::<Activity>().acquire()?;
    app.exit(0);
    Ok(())
}

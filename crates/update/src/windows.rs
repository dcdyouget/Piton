use std::io::Read;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail, ensure};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

const BACKUP: &str = "piton.exe.old";
const INCOMING: &str = ".piton-update-incoming.exe";
const VERSION_FILE: &str = "piton-version";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{3945E8D2-1AC0-48D3-B672-BAF1DBA36B25}_is1";
const BETA: &str = "beta";
const COMPLETING: &str = ".piton-completing.lock";

pub fn version_files(directory: &Path, version: &str) -> PathBuf {
    directory.join(BETA).join(version)
}

pub(super) fn is_managed(exe: &Path) -> bool {
    exe.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("piton.exe"))
        && exe.is_file()
        && exe.parent().is_some_and(|directory| {
            installed_version(directory)
                .is_some_and(|version| files_complete(&version_files(directory, &version)))
        })
}

pub(super) fn managed_directory(exe: &Path) -> Option<PathBuf> {
    if is_managed(exe) {
        return exe.parent().map(Path::to_path_buf);
    }
    let engine = exe.parent()?;
    let version = engine.parent()?;
    let folder = version.parent()?;
    if exe.file_name()? != "piton-engine.exe"
        || engine.file_name()? != "engine"
        || folder.file_name()? != BETA
        || !valid_version(version.file_name()?.to_str()?)
        || !files_complete(version)
    {
        return None;
    }
    let directory = folder.parent()?;
    is_managed(&directory.join("piton.exe")).then(|| directory.to_path_buf())
}

pub fn artifact(version: &str) -> String {
    format!("piton-{version}-windows-x64.zip")
}

fn valid_version(version: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let (core, beta) = match version.split_once("-beta.") {
        Some((core, beta)) => (core, Some(beta)),
        None => (version, None),
    };
    core.split('.').count() == 3 && core.split('.').all(digits) && beta.is_none_or(digits)
}

fn expected_checksum<'a>(manifest: &'a super::Manifest, file: &str) -> anyhow::Result<&'a str> {
    let expected = manifest
        .files
        .get(file)
        .and_then(|meta| meta.sha256.as_deref())
        .context("Windows updates require a SHA-256 checksum")?;
    ensure!(
        expected.len() == 64 && expected.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid SHA-256 checksum"
    );
    Ok(expected)
}

async fn verify_staged_version(staged: &Path, identity: &str, version: &str) -> anyhow::Result<()> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        tokio::process::Command::new(staged)
            .arg("--version")
            .creation_flags(CREATE_NO_WINDOW)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("staged executable version check timed out")??;
    ensure!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout).trim() == format!("{identity} {version}"),
        "staged {identity} has the wrong version or cannot run"
    );
    Ok(())
}

pub async fn stage(
    edge_url: &str,
    manifest: &super::Manifest,
    directory: &Path,
) -> anyhow::Result<PathBuf> {
    ensure!(
        valid_version(&manifest.version),
        "invalid Windows release version"
    );
    let file = artifact(&manifest.version);
    expected_checksum(manifest, &file)?;
    let temporary = super::desktop::stage_directory(directory)?;
    let root = temporary.path();
    if let Some(from) = installed_version(directory) {
        ensure!(
            super::version_newer(&manifest.version, &from),
            "Piton {from} is already installed. Reopen it to check for updates."
        );
        std::fs::write(root.join("from"), from)?;
    }
    let archive = root.join(&file);
    super::download_release_file(edge_url, manifest, &file, &archive).await?;
    let system =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let output = tokio::process::Command::new(system.join(r"System32\tar.exe"))
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(root)
        .creation_flags(CREATE_NO_WINDOW)
        .kill_on_drop(true)
        .output()
        .await
        .context("unpacking the update")?;
    ensure!(
        output.status.success(),
        "unpacking the update failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    std::fs::remove_file(&archive)?;
    let files = version_files(root, &manifest.version);
    ensure!(
        files_complete(&files) && files.join("plugins-builtin").is_dir(),
        "the Windows package is missing its engine, UI or plugins"
    );
    for crt in ["msvcp140.dll", "vcruntime140.dll"] {
        ensure!(
            root.join(crt).is_file() && files.join("engine").join(crt).is_file(),
            "the Windows package is missing {crt}"
        );
    }
    let staged = root.join("piton.exe");
    verify_staged_version(&staged, "piton", &manifest.version).await?;
    verify_staged_version(
        &files.join("engine/piton-engine.exe"),
        "piton-engine",
        &manifest.version,
    )
    .await?;
    std::fs::write(root.join("sha256"), digest(&staged)?)?;
    std::fs::write(root.join("version"), &manifest.version)?;
    let _ = temporary.keep();
    Ok(staged)
}

fn install_version_files(staged: &Path, directory: &Path, version: &str) -> anyhow::Result<()> {
    let source = version_files(
        staged.parent().context("missing staging directory")?,
        version,
    );
    let target = version_files(directory, version);
    if files_complete(&target) {
        if !source.exists() {
            ensure!(
                staged.with_file_name(".engine-trial").is_file(),
                "staged engine and UI are missing"
            );
            return Ok(());
        }
        if same_version_contents(&source, &target)? {
            return Ok(());
        }
    }
    ensure!(
        files_complete(&source),
        "the update has no complete engine and UI for {version}"
    );
    std::fs::create_dir_all(directory.join(BETA))?;
    if target.exists() {
        ensure!(
            remove_whole(&target),
            "{} is in use and incomplete",
            target.display()
        );
    }
    std::fs::rename(&source, &target)
        .with_context(|| format!("installing the engine and UI for {version}"))
}

// A previous attempt can leave a complete-looking directory for this version.
fn same_version_contents(source: &Path, target: &Path) -> anyhow::Result<bool> {
    if !target.is_dir() {
        return Ok(false);
    }
    let mut count = 0;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let other = target.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            if !same_version_contents(&entry.path(), &other)? {
                return Ok(false);
            }
        } else if !other.is_file() || digest(&entry.path())? != digest(&other)? {
            return Ok(false);
        }
        count += 1;
    }
    Ok(count == std::fs::read_dir(target)?.count())
}

pub(super) async fn stage_trial(
    edge_url: &str,
    manifest: &super::Manifest,
    directory: &Path,
) -> anyhow::Result<PathBuf> {
    let staged = stage(edge_url, manifest, directory).await?;
    let result = (|| {
        let _lock = lock_completion_blocking(directory, std::time::Duration::from_secs(30))?;
        std::fs::write(staged.with_file_name(".engine-trial"), b"")?;
        install_version_files(&staged, directory, &manifest.version)
    })();
    if let Err(err) = result {
        let _ = std::fs::remove_dir_all(staged.parent().unwrap());
        return Err(err);
    }
    Ok(staged)
}

fn files_complete(files: &Path) -> bool {
    files.join("engine/piton-engine.exe").is_file() && files.join("ui/app.luau").is_file()
}

fn remove_whole(dir: &Path) -> bool {
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else {
        return false;
    };
    // A separate running engine may be using this version even when the desktop
    // has moved on. Hold an exclusive read while renaming the entire tree.
    use std::os::windows::fs::OpenOptionsExt;
    let engine = dir.join("engine/piton-engine.exe");
    let _engine = if engine.is_file() {
        match std::fs::File::options()
            .read(true)
            .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_DELETE)
            .open(engine)
        {
            Ok(file) => Some(file),
            Err(_) => return false,
        }
    } else {
        None
    };
    let aside = parent.join(format!(
        ".{}.removing-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    if std::fs::rename(dir, &aside).is_err() {
        return false;
    }
    let _ = std::fs::remove_dir_all(&aside);
    true
}

fn remove_version_files(directory: &Path, keep: &str) {
    let installed = directory.join(BETA);
    let Ok(entries) = std::fs::read_dir(&installed) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') && name.to_string_lossy().contains(".removing-")
        {
            let _ = std::fs::remove_dir_all(entry.path());
        } else if super::version_newer(keep, &name.to_string_lossy()) {
            remove_whole(&entry.path());
        }
    }
    let _ = std::fs::remove_dir(&installed);
}

pub fn install_directory(exe: &Path) -> Option<PathBuf> {
    match std::env::var_os(super::INSTALLED_AT_ENV) {
        Some(directory) => Some(PathBuf::from(directory)),
        None => exe.parent().map(Path::to_path_buf),
    }
}

fn try_lock_completion(directory: &Path) -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(directory.join(COMPLETING))
        .ok()
}

fn lock_completion_blocking(
    directory: &Path,
    wait: std::time::Duration,
) -> anyhow::Result<std::fs::File> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        if let Some(file) = try_lock_completion(directory) {
            return Ok(file);
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "another start of Piton is completing this installation; try again in a moment"
        );
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

fn verify(staged: &Path) -> anyhow::Result<()> {
    let expected = std::fs::read_to_string(staged.with_file_name("sha256"))?;
    verify_digest(staged, expected.trim())
}

fn verify_digest(path: &Path, expected: &str) -> anyhow::Result<()> {
    ensure!(
        digest(path)?.eq_ignore_ascii_case(expected),
        "staged update checksum mismatch"
    );
    Ok(())
}

fn digest(path: &Path) -> anyhow::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn apply(staged: &Path, directory: &Path, relaunch: bool) -> anyhow::Result<()> {
    let _lock = lock_completion_blocking(directory, std::time::Duration::from_secs(30))?;
    apply_locked(staged, directory, relaunch)
}

fn apply_locked(staged: &Path, directory: &Path, relaunch: bool) -> anyhow::Result<()> {
    let installed = directory.join("piton.exe");
    ensure!(
        std::env::current_exe()?.canonicalize()? == installed.canonicalize()?,
        "update must run from its installation"
    );
    let version = std::fs::read_to_string(staged.with_file_name("version"))?;
    install_staged(staged, directory, &version, relaunch)?;
    let _ = std::fs::remove_dir_all(staged.parent().context("missing staging directory")?);
    Ok(())
}

pub(super) fn commit_trial(incoming: &Path, directory: &Path, version: &str) -> anyhow::Result<()> {
    let _lock = lock_completion_blocking(directory, std::time::Duration::from_secs(30))?;
    install_staged(incoming, directory, version, false)
}

fn install_staged(
    staged: &Path,
    directory: &Path,
    version: &str,
    relaunch: bool,
) -> anyhow::Result<()> {
    ensure!(valid_version(version), "invalid Windows update version");
    verify(staged)?;
    let installed = directory.join("piton.exe");
    recover_from_backup(&installed)?;
    let from = std::fs::read_to_string(staged.with_file_name("from"))?;
    ensure!(
        installed_version(directory).as_deref() == Some(from.as_str()),
        "the installed version changed while the update was staged"
    );
    ensure!(
        super::version_newer(version, &from),
        "Piton {from} is already installed. Reopen it to check for updates."
    );
    install_version_files(staged, directory, version)?;
    let root = staged.parent().context("missing staging directory")?;
    with_support_files(root, directory, || {
        swap_into_place(staged, &installed)?;
        if relaunch {
            let started = std::process::Command::new(&installed)
                .args(["--wait-for-exit", &std::process::id().to_string()])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
            if let Err(error) = started {
                // The new image never launched. Keep the previous installation usable.
                std::fs::rename(directory.join(BACKUP), &installed)
                    .context("restoring the previous desktop after relaunch failed")?;
                return Err(error).context("relaunching the updated desktop");
            }
        }
        Ok(())
    })?;
    refresh_installer_version(directory, version);
    // The PE version resource is authoritative, including when this hint cannot be written.
    let _ = std::fs::write(directory.join(VERSION_FILE), version);
    Ok(())
}

// The per-user installer and the ZIP share root CRTs and notices. Keep their old
// images until the executable swap completes, so a locked file leaves a retryable install.
fn with_support_files(
    source: &Path,
    destination: &Path,
    finish: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
            || ["LICENSE", "THIRD_PARTY_NOTICES.md", "About.txt"]
                .iter()
                .any(|item| name == *item)
        {
            files.push((path, destination.join(name)));
        }
    }
    fn notices(
        source: &Path,
        destination: &Path,
        files: &mut Vec<(PathBuf, PathBuf)>,
    ) -> anyhow::Result<()> {
        std::fs::create_dir_all(destination)?;
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            let target = destination.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                notices(&entry.path(), &target, files)?;
            } else {
                files.push((entry.path(), target));
            }
        }
        Ok(())
    }
    if source.join("licenses").is_dir() {
        notices(
            &source.join("licenses"),
            &destination.join("licenses"),
            &mut files,
        )?;
    }

    let mut changed = Vec::new();
    let result = (|| {
        for (path, target) in files {
            if target.is_file() && digest(&path)? == digest(&target)? {
                continue;
            }
            let parent = target.parent().context("missing support file directory")?;
            let copy = tempfile::NamedTempFile::new_in(parent)?.into_temp_path();
            std::fs::copy(&path, &copy)?;
            let backup = if target.exists() {
                let backup = tempfile::Builder::new()
                    .prefix(".piton-retired-")
                    .tempfile_in(parent)?
                    .into_temp_path();
                // A running Windows DLL can be renamed even when it cannot be overwritten.
                std::fs::rename(&target, &backup)
                    .with_context(|| format!("replacing {}", target.display()))?;
                Some(backup)
            } else {
                None
            };
            changed.push((target.clone(), backup));
            std::fs::rename(&copy, &target)
                .with_context(|| format!("installing {}", target.display()))?;
        }
        finish()
    })();
    if let Err(mut error) = result {
        for (target, backup) in changed.into_iter().rev() {
            let restored = match backup {
                Some(backup) => std::fs::rename(&backup, &target).map_err(|err| {
                    let _ = backup.keep();
                    err
                }),
                None if target.exists() => std::fs::remove_file(&target),
                None => Ok(()),
            };
            if let Err(err) = restored {
                error = error.context(format!("could not restore {}: {err}", target.display()));
            }
        }
        return Err(error);
    }
    Ok(())
}

fn recover_from_backup(installed: &Path) -> anyhow::Result<()> {
    let Some(directory) = installed.parent() else {
        return Ok(());
    };
    let backup = directory.join(BACKUP);
    if !backup.exists() {
        return Ok(());
    }
    if installed.exists() {
        let _ = std::fs::remove_file(&backup);
        return Ok(());
    }
    std::fs::rename(&backup, installed)
        .context("restoring the installation from its pre-update backup")
}

fn swap_into_place(staged: &Path, installed: &Path) -> anyhow::Result<()> {
    let directory = installed
        .parent()
        .context("installation has no parent directory")?;
    let backup = directory.join(BACKUP);
    let incoming = directory.join(INCOMING);
    let expected = std::fs::read_to_string(staged.with_file_name("sha256"))
        .context("reading the staged checksum")?;
    let expected = expected.trim().to_owned();

    if let Err(err) = std::fs::copy(staged, &incoming)
        .and_then(|_| verify_digest(&incoming, &expected).map_err(std::io::Error::other))
    {
        let _ = std::fs::remove_file(&incoming);
        return Err(err).context("copying the staged update into the installation directory");
    }

    if let Err(err) = std::fs::rename(installed, &backup) {
        let _ = std::fs::remove_file(&incoming);
        return Err(err).context("moving the running executable aside for replacement");
    }
    if let Err(err) = std::fs::rename(&incoming, installed) {
        std::fs::rename(&backup, installed)
            .context("restoring the previous executable after a failed update")?;
        return Err(err).context("installing the updated executable");
    }
    Ok(())
}

pub(super) fn installed_version(directory: &Path) -> Option<String> {
    embedded_version(&directory.join("piton.exe")).or_else(|| {
        std::fs::read_to_string(directory.join(VERSION_FILE))
            .ok()
            .map(|version| version.trim().to_owned())
            .filter(|version| valid_version(version))
    })
}

// Both the original installer and the portable zip embed ProductVersion in piton.rc.
// Read the installed image, even when the running engine belongs to another version.
fn embedded_version(exe: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    let path: Vec<u16> = exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut()) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u32; (size as usize).div_ceil(4)];
    if unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let string = |key: &str| -> Option<String> {
        let key = wide(&format!(r"\StringFileInfo\040904b0\{key}"));
        let mut value = std::ptr::null_mut();
        let mut len = 0;
        if unsafe { VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut value, &mut len) } == 0
            || value.is_null()
            || len == 0
        {
            return None;
        }
        let chars = unsafe { std::slice::from_raw_parts(value.cast::<u16>(), len as usize) };
        String::from_utf16(chars.strip_suffix(&[0]).unwrap_or(chars)).ok()
    };
    if string("ProductName")?.trim_end_matches('\0') != "Piton" {
        return None;
    }
    let version = string("ProductVersion")?.trim_end_matches('\0').to_owned();
    valid_version(&version).then_some(version)
}

pub fn wait_for_exit(pid: u32) -> anyhow::Result<()> {
    ensure!(pid != std::process::id(), "cannot wait for own process");
    wait_for_exit_impl(pid)?;
    cleanup_previous_image();
    Ok(())
}

fn wait_for_exit_impl(pid: u32) -> anyhow::Result<()> {
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if raw.is_null() {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(());
        }
        return Err(error).context("opening previous instance");
    }
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    if unsafe { WaitForSingleObject(process.as_raw_handle(), 60000) } != WAIT_OBJECT_0 {
        bail!("previous instance did not exit within 60 seconds");
    }
    Ok(())
}

pub fn cleanup_previous_image() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if is_managed(&exe) {
        let Some(directory) = exe.parent() else {
            return;
        };
        let Some(_lock) = try_lock_completion(directory) else {
            return;
        };
        if installed_version(directory).as_deref() == Some(super::app_version()) {
            let _ = remove_own_backup();
            remove_version_files(directory, super::app_version());
        }
    }
}

fn refresh_installer_version(directory: &Path, version: &str) {
    refresh_installer_version_at(UNINSTALL_KEY, directory, version);
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn refresh_installer_version_at(subkey: &str, directory: &Path, version: &str) {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey,
        RegOpenKeyExW, RegSetValueExW,
    };
    let path = wide(subkey);
    let mut key: HKEY = std::ptr::null_mut();
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            &mut key,
        )
    };
    if opened != ERROR_SUCCESS {
        return;
    }
    let location = read_string(key, "InstallLocation");
    if !installer_owns(location.as_deref(), directory) {
        tracing::info!(
            directory = %directory.display(),
            installer = location.as_deref().unwrap_or(""),
            "not the installer's installation; its DisplayVersion is left as it is"
        );
        unsafe { RegCloseKey(key) };
        return;
    }
    let name = wide("DisplayVersion");
    let data = wide(version);
    let status = unsafe {
        RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * std::mem::size_of::<u16>()) as u32,
        )
    };
    unsafe { RegCloseKey(key) };
    if status != ERROR_SUCCESS {
        tracing::warn!(status, "could not update the installer's DisplayVersion");
    }
}

fn read_string(key: windows_sys::Win32::System::Registry::HKEY, name: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};
    let name = wide(name);
    let mut bytes: u32 = 0;
    let sized = unsafe {
        RegGetValueW(
            key,
            std::ptr::null(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut bytes,
        )
    };
    if sized != ERROR_SUCCESS || bytes == 0 {
        return None;
    }
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2)];
    let read = unsafe {
        RegGetValueW(
            key,
            std::ptr::null(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if read != ERROR_SUCCESS {
        return None;
    }
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..end]))
}

fn installer_owns(location: Option<&str>, directory: &Path) -> bool {
    let Some(location) = location.map(str::trim).filter(|l| !l.is_empty()) else {
        return false;
    };
    let spelt = |path: &Path| {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let text = path.to_string_lossy().replace('/', "\\");
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned();
        text.trim_end_matches('\\').to_lowercase()
    };
    spelt(Path::new(location)) == spelt(directory)
}

fn remove_own_backup() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let Some(directory) = exe.parent() else {
        return Ok(());
    };
    std::fs::remove_file(directory.join(BACKUP))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoDeleteHandle(*mut core::ffi::c_void);
    impl NoDeleteHandle {
        fn open(path: &Path) -> Self {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Foundation::GENERIC_READ;
            use windows_sys::Win32::Storage::FileSystem::{
                CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
            };
            let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
            wide.push(0);
            let raw = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            assert!(
                raw != -1isize as _,
                "CreateFileW failed: {}",
                std::io::Error::last_os_error()
            );
            Self(raw)
        }
    }
    impl Drop for NoDeleteHandle {
        fn drop(&mut self) {
            use windows_sys::Win32::Foundation::CloseHandle;
            unsafe { CloseHandle(self.0) };
        }
    }

    fn staged_with(dir: &Path, bytes: &[u8]) -> PathBuf {
        let staged = dir.join("piton.exe");
        std::fs::write(&staged, bytes).unwrap();
        std::fs::write(dir.join("sha256"), format!("{:x}", Sha256::digest(bytes))).unwrap();
        staged
    }

    #[test]
    fn only_the_installers_own_folder_is_its_installation() {
        let install = tempfile::tempdir().unwrap();
        let dir = install.path();
        let text = dir.to_string_lossy().into_owned();
        assert!(installer_owns(Some(&format!("{text}\\")), dir));
        assert!(installer_owns(Some(&text.to_uppercase()), dir));
        assert!(installer_owns(Some(&text.replace('\\', "/")), dir));
        assert!(installer_owns(Some(&format!("  {text}  ")), dir));
        let other = tempfile::tempdir().unwrap();
        assert!(!installer_owns(Some(&other.path().to_string_lossy()), dir));
        let inner = dir.join("beta");
        std::fs::create_dir(&inner).unwrap();
        assert!(!installer_owns(Some(&text), &inner));
        assert!(!installer_owns(None, dir));
        assert!(!installer_owns(Some(""), dir));
    }

    #[test]
    fn a_copy_elsewhere_leaves_the_installers_version_alone() {
        use windows_sys::Win32::Foundation::ERROR_SUCCESS;
        use windows_sys::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_OPTION_VOLATILE, REG_SZ, RegCloseKey,
            RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegSetValueExW,
        };
        let subkey = format!(r"Software\piton-test-uninstall-{}", std::process::id());
        let path = wide(&subkey);
        let mut key: HKEY = std::ptr::null_mut();
        let made = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_VOLATILE,
                KEY_ALL_ACCESS,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            )
        };
        assert_eq!(made, ERROR_SUCCESS);
        let set = |name: &str, value: &str| {
            let (name, data) = (wide(name), wide(value));
            let status = unsafe {
                RegSetValueExW(
                    key,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    data.as_ptr().cast(),
                    (data.len() * 2) as u32,
                )
            };
            assert_eq!(status, ERROR_SUCCESS);
        };
        let installed = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        set(
            "InstallLocation",
            &format!("{}\\", installed.path().display()),
        );
        set("DisplayVersion", "0.2.139-beta.6");

        refresh_installer_version_at(&subkey, elsewhere.path(), "0.2.140");
        assert_eq!(
            read_string(key, "DisplayVersion").as_deref(),
            Some("0.2.139-beta.6")
        );

        refresh_installer_version_at(&subkey, installed.path(), "0.2.140");
        assert_eq!(
            read_string(key, "DisplayVersion").as_deref(),
            Some("0.2.140")
        );

        let name = wide("InstallLocation");
        assert_eq!(
            unsafe { RegDeleteValueW(key, name.as_ptr()) },
            ERROR_SUCCESS
        );
        refresh_installer_version_at(&subkey, installed.path(), "0.2.141");
        assert_eq!(
            read_string(key, "DisplayVersion").as_deref(),
            Some("0.2.140")
        );

        unsafe {
            RegCloseKey(key);
            RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr());
        }
    }

    #[test]
    fn a_packaged_desktop_and_its_engine_share_one_installation() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("piton.exe");
        std::fs::write(&exe, "").unwrap();
        assert!(!is_managed(&exe));
        let files = version_files(dir.path(), "1.2.3");
        std::fs::create_dir_all(files.join("engine")).unwrap();
        std::fs::create_dir_all(files.join("ui")).unwrap();
        let engine = files.join("engine/piton-engine.exe");
        std::fs::write(&engine, "").unwrap();
        std::fs::write(files.join("ui/app.luau"), "").unwrap();
        std::fs::write(dir.path().join(VERSION_FILE), "1.2.3").unwrap();
        assert!(is_managed(&exe));
        assert_eq!(managed_directory(&engine).as_deref(), Some(dir.path()));
        assert!(!is_managed(&dir.path().join("another.exe")));
    }

    #[test]
    fn a_beta_s_version_names_files_and_nothing_else_does() {
        assert!(valid_version("0.2.137"));
        assert!(valid_version("0.2.137-beta.1"));
        for bad in [
            "",
            "0.2.",
            "0.2.137-beta.",
            "0.2.137-rc.1",
            r"..\..\evil",
            "0.2.137-beta.1/x",
        ] {
            assert!(!valid_version(bad), "{bad}");
        }
    }

    #[test]
    fn trial_places_target_resources_beside_the_running_version() {
        let install = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(version_files(install.path(), "1.0.0")).unwrap();
        let incoming = version_files(stage.path(), "2.0.0");
        std::fs::create_dir_all(incoming.join("engine")).unwrap();
        std::fs::create_dir_all(incoming.join("ui")).unwrap();
        std::fs::write(incoming.join("engine/piton-engine.exe"), "").unwrap();
        std::fs::write(incoming.join("ui/app.luau"), "").unwrap();
        let staged = stage.path().join("piton.exe");
        std::fs::write(staged.with_file_name(".engine-trial"), "").unwrap();
        // A stale target may already have both entry points and still contain a wrong engine.
        let stale = version_files(install.path(), "2.0.0");
        std::fs::create_dir_all(stale.join("engine")).unwrap();
        std::fs::create_dir_all(stale.join("ui")).unwrap();
        std::fs::write(
            stale.join("engine/piton-engine.exe"),
            "incomplete previous attempt",
        )
        .unwrap();
        std::fs::write(stale.join("ui/app.luau"), "").unwrap();
        install_version_files(&staged, install.path(), "2.0.0").unwrap();
        assert!(
            std::fs::read(stale.join("engine/piton-engine.exe"))
                .unwrap()
                .is_empty()
        );
        install_version_files(&staged, install.path(), "2.0.0").unwrap();
        remove_version_files(install.path(), "1.0.0");
        assert!(files_complete(&version_files(install.path(), "2.0.0")));
        assert!(version_files(install.path(), "1.0.0").is_dir());
    }

    #[test]
    fn root_runtime_and_notices_update_without_touching_uninstaller_or_app() {
        let install = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir().unwrap();
        for name in ["vcruntime140.dll", "piton.exe", "unins000.exe"] {
            std::fs::write(install.path().join(name), "old").unwrap();
            std::fs::write(stage.path().join(name), "new").unwrap();
        }
        std::fs::create_dir_all(stage.path().join("licenses/fonts")).unwrap();
        std::fs::write(stage.path().join("licenses/fonts/OFL.txt"), "license").unwrap();
        assert!(
            with_support_files(stage.path(), install.path(), || bail!("swap refused")).is_err()
        );
        assert_eq!(
            std::fs::read(install.path().join("vcruntime140.dll")).unwrap(),
            b"old"
        );
        assert!(!install.path().join("licenses/fonts/OFL.txt").exists());
        with_support_files(stage.path(), install.path(), || Ok(())).unwrap();
        assert_eq!(
            std::fs::read(install.path().join("vcruntime140.dll")).unwrap(),
            b"new"
        );
        assert_eq!(
            std::fs::read(install.path().join("licenses/fonts/OFL.txt")).unwrap(),
            b"license"
        );
        for name in ["piton.exe", "unins000.exe"] {
            assert_eq!(std::fs::read(install.path().join(name)).unwrap(), b"old");
        }
    }

    #[test]
    fn a_version_in_use_is_kept_whole() {
        let install = tempfile::tempdir().unwrap();
        let running = version_files(install.path(), "0.2.140");
        std::fs::create_dir_all(running.join("engine")).unwrap();
        std::fs::create_dir_all(running.join("ui")).unwrap();
        std::fs::write(running.join("ui").join("app.luau"), "").unwrap();
        let engine = running.join("engine").join("piton-engine.exe");
        std::fs::write(&engine, "").unwrap();
        let lock = NoDeleteHandle::open(&engine);
        remove_version_files(install.path(), "0.2.141");
        assert!(
            running.join("ui").join("app.luau").is_file(),
            "its scripts stay"
        );
        drop(lock);
        remove_version_files(install.path(), "0.2.141");
        assert!(!running.exists());
    }

    #[test]
    fn changed_staging_file_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("piton.exe");
        std::fs::write(&exe, b"original").unwrap();
        std::fs::write(
            dir.path().join("sha256"),
            format!("{:x}", Sha256::digest(b"original")),
        )
        .unwrap();
        verify(&exe).unwrap();
        std::fs::write(&exe, b"changed").unwrap();
        assert!(verify(&exe).is_err());
    }

    #[test]
    fn failed_swap_after_old_image_moved_restores_the_installation() {
        let install = tempfile::tempdir().unwrap();
        let installed = install.path().join("piton.exe");
        std::fs::write(&installed, b"old image").unwrap();
        let stage = tempfile::tempdir().unwrap();
        let staged = staged_with(stage.path(), b"new image");

        let incoming = install.path().join(INCOMING);
        std::fs::write(&incoming, b"placeholder").unwrap();
        let lock = NoDeleteHandle::open(&incoming);

        let error = swap_into_place(&staged, &installed).unwrap_err();
        drop(lock);
        assert!(
            error
                .to_string()
                .contains("installing the updated executable"),
            "unexpected error: {error:#}"
        );
        assert_eq!(std::fs::read(&installed).unwrap(), b"old image");
        assert!(!install.path().join(BACKUP).exists());

        swap_into_place(&staged, &installed).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"new image");
        assert!(!incoming.exists());
        assert!(install.path().join(BACKUP).exists());
    }

    #[test]
    fn corrupt_copy_is_rejected_before_the_installation_moves() {
        let install = tempfile::tempdir().unwrap();
        let installed = install.path().join("piton.exe");
        std::fs::write(&installed, b"old image").unwrap();
        let stage = tempfile::tempdir().unwrap();
        let staged = staged_with(stage.path(), b"new image");
        std::fs::write(&staged, b"tampered").unwrap();

        let error = swap_into_place(&staged, &installed).unwrap_err();
        assert!(
            error.to_string().contains("copying the staged update"),
            "unexpected error: {error:#}"
        );
        assert_eq!(std::fs::read(&installed).unwrap(), b"old image");
        assert!(!install.path().join(BACKUP).exists());
    }

    #[test]
    fn backup_recovers_a_missing_installation_and_clears_when_intact() {
        let install = tempfile::tempdir().unwrap();
        let installed = install.path().join("piton.exe");
        let backup = install.path().join(BACKUP);
        std::fs::write(&backup, b"survivor").unwrap();

        recover_from_backup(&installed).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"survivor");
        assert!(!backup.exists());

        std::fs::write(&backup, b"stale").unwrap();
        recover_from_backup(&installed).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"survivor");
        assert!(!backup.exists());
    }

    #[tokio::test]
    async fn an_older_running_desktop_cannot_replace_a_newer_installed_image() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(VERSION_FILE), "2.0.0").unwrap();
        for version in ["1.5.0", "2.0.0"] {
            let manifest = super::super::Manifest {
                version: version.into(),
                files: [(
                    artifact(version),
                    super::super::FileMeta {
                        size: 1,
                        sha256: Some("0".repeat(64)),
                    },
                )]
                .into(),
                ..Default::default()
            };
            let error = stage("http://127.0.0.1:1", &manifest, dir.path())
                .await
                .unwrap_err();
            assert!(error.to_string().contains("2.0.0 is already installed"));
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn missing_checksum_is_rejected_before_download() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = super::super::Manifest {
            version: "1.2.3".into(),
            ..Default::default()
        };
        assert!(
            stage("http://127.0.0.1:1", &manifest, dir.path())
                .await
                .unwrap_err()
                .to_string()
                .contains("checksum")
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    #[ignore = "runs with the Windows release ZIP built by the packaging job"]
    async fn release_zip_updates_an_installed_desktop() {
        use std::io::Write;
        let version = std::env::var("PITON_VERSION").unwrap();
        let archive = PathBuf::from(std::env::var_os("PITON_TEST_WINDOWS_ZIP").unwrap());
        let size = archive.metadata().unwrap().len();
        let manifest = super::super::Manifest {
            version: version.clone(),
            files: [(
                artifact(&version),
                super::super::FileMeta {
                    size,
                    sha256: Some(digest(&archive).unwrap()),
                },
            )]
            .into(),
            ..Default::default()
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            socket.read(&mut request).unwrap();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            std::io::copy(&mut std::fs::File::open(archive).unwrap(), &mut socket).unwrap();
        });
        let install = tempfile::tempdir().unwrap();
        let old = "0.0.0";
        std::fs::write(install.path().join("piton.exe"), b"previous desktop").unwrap();
        std::fs::write(install.path().join(VERSION_FILE), old).unwrap();
        let old_engine = version_files(install.path(), old).join("engine/piton-engine.exe");
        std::fs::create_dir_all(old_engine.parent().unwrap()).unwrap();
        std::fs::write(&old_engine, b"running engine").unwrap();
        let _lock = NoDeleteHandle::open(&old_engine);
        let staged = stage(&base, &manifest, install.path()).await.unwrap();
        server.join().unwrap();
        install_staged(&staged, install.path(), &version, false).unwrap();
        assert_eq!(std::fs::read(&old_engine).unwrap(), b"running engine");
        assert_eq!(
            embedded_version(&install.path().join("piton.exe")),
            Some(version.clone())
        );
        std::fs::remove_file(install.path().join(VERSION_FILE)).unwrap();
        assert!(
            is_managed(&install.path().join("piton.exe")),
            "the PE also identifies a markerless release"
        );
        let helper = version_files(install.path(), &version).join("engine/piton-engine.exe");
        assert_eq!(managed_directory(&helper).as_deref(), Some(install.path()));
        verify_staged_version(&install.path().join("piton.exe"), "piton", &version)
            .await
            .unwrap();
        verify_staged_version(&helper, "piton-engine", &version)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn corrupt_download_preserves_install_and_removes_staging() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut request = [0u8; 4096];
            let _ = socket.read(&mut request).unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\ncorrupt",
                )
                .unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let installed = dir.path().join("piton.exe");
        std::fs::write(&installed, b"existing installation").unwrap();
        let manifest = super::super::Manifest {
            version: "1.2.3".into(),
            files: [(
                artifact("1.2.3"),
                super::super::FileMeta {
                    size: 7,
                    sha256: Some(format!("{:x}", Sha256::digest(b"expected"))),
                },
            )]
            .into(),
            ..Default::default()
        };
        let error = stage(&base, &manifest, dir.path()).await.unwrap_err();
        server.join().unwrap();
        assert!(error.to_string().contains("checksum mismatch"));
        assert_eq!(std::fs::read(&installed).unwrap(), b"existing installation");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

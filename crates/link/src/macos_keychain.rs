//! Login-Keychain entries shared only by the Piton UI and its exact engine binary.
//! No allow-all ACL, shell invocation, plaintext fallback, or credential argv.
use crate::{Error, KEYCHAIN_SERVICE, Result};
use core_foundation::{
    array::{CFArray, CFArrayRef},
    base::{CFType, CFTypeRef, TCFType},
    boolean::CFBoolean,
    data::CFData,
    dictionary::CFDictionary,
    string::{CFString, CFStringRef},
};
use security_framework_sys::{
    base::{SecAccessRef, errSecDuplicateItem, errSecItemNotFound},
    item::*,
    keychain::{
        SecKeychainGetUserInteractionAllowed, SecKeychainOpen, SecKeychainSetUserInteractionAllowed,
    },
    keychain_item::{SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate},
};
use std::{
    ffi::CString,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
};

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTrustedApplicationCreateFromPath(
        path: *const std::ffi::c_char,
        app: *mut CFTypeRef,
    ) -> i32;
    fn SecAccessCreate(
        description: CFStringRef,
        trusted: CFArrayRef,
        access: *mut SecAccessRef,
    ) -> i32;
    static kSecAttrAccess: CFStringRef;
    static kSecUseAuthenticationUIFail: CFStringRef;
}

enum Operation {
    Read(String),
    Write(String, String),
    Delete(String),
}
type Job = (Operation, std::sync::mpsc::Sender<Result<Option<String>>>);

// Classic macOS Keychain ignores per-query authentication-UI flags for ACL
// prompts (verified with an isolated keychain). Only this serialized worker may
// call native Keychain APIs. Restore the process flag before replying; Provider
// CLI Keychain operations run in their own processes and are unaffected.
struct InteractionGuard(u8);
impl InteractionGuard {
    fn enter() -> Result<Self> {
        let mut previous = 0;
        check(unsafe { SecKeychainGetUserInteractionAllowed(&mut previous) })?;
        check(unsafe { SecKeychainSetUserInteractionAllowed(0) })?;
        Ok(Self(previous))
    }
}
impl Drop for InteractionGuard {
    fn drop(&mut self) {
        unsafe {
            SecKeychainSetUserInteractionAllowed(self.0);
        }
    }
}
fn run(operation: Operation) -> Result<Option<String>> {
    static WORKER: std::sync::OnceLock<std::result::Result<std::sync::mpsc::Sender<Job>, ()>> =
        std::sync::OnceLock::new();
    let worker = WORKER
        .get_or_init(|| {
            let (send, receive) = std::sync::mpsc::channel::<Job>();
            std::thread::Builder::new()
                .name("piton-keychain".into())
                .spawn(move || {
                    for (operation, reply) in receive {
                        let result = (|| {
                            let _guard = InteractionGuard::enter()?;
                            match operation {
                                Operation::Read(account) => read_inner(&account).map(Some),
                                Operation::Write(account, key) => {
                                    write_inner(&account, &key).map(|()| None)
                                }
                                Operation::Delete(account) => delete_inner(&account).map(|()| None),
                            }
                        })();
                        let _ = reply.send(result);
                    }
                })
                .map(|_| send)
                .map_err(|_| ())
        })
        .as_ref()
        .map_err(|_| Error::Keychain)?;
    let (reply, response) = std::sync::mpsc::channel();
    worker
        .send((operation, reply))
        .map_err(|_| Error::Keychain)?;
    response.recv().map_err(|_| Error::Keychain)?
}
pub(super) fn read(account: &str) -> Result<String> {
    run(Operation::Read(account.into()))?.ok_or(Error::Keychain)
}
pub(super) fn write(account: &str, key: &str) -> Result<()> {
    run(Operation::Write(account.into(), key.into())).map(|_| ())
}
pub(super) fn delete(account: &str) -> Result<()> {
    run(Operation::Delete(account.into())).map(|_| ())
}

type Pairs = Vec<(CFString, CFType)>;
fn pair(key: CFStringRef, value: impl TCFType) -> (CFString, CFType) {
    (
        unsafe { CFString::wrap_under_get_rule(key) },
        value.into_CFType(),
    )
}
fn check(status: i32) -> Result<()> {
    match status {
        0 => Ok(()),
        value if value == errSecItemNotFound => Err(Error::MissingKey),
        _ => Err(Error::Keychain),
    }
}

/// An existing, already unlocked *temporary* keychain may be selected by debug
/// integration tests. The library never opens/unlocks the user's keychain by password.
fn test_keychain() -> Result<Option<CFType>> {
    if !cfg!(debug_assertions) {
        return Ok(None);
    }
    let Some(path) = std::env::var_os("PITON_LINK_TEST_KEYCHAIN") else {
        return Ok(None);
    };
    let path = PathBuf::from(path);
    let root = std::env::temp_dir()
        .canonicalize()
        .map_err(|_| Error::Keychain)?;
    let canonical = path.canonicalize().map_err(|_| Error::Keychain)?;
    if !canonical.starts_with(root)
        || canonical.file_name().and_then(|s| s.to_str()) != Some("piton-test.keychain-db")
    {
        return Err(Error::Keychain);
    }
    let path = CString::new(canonical.as_os_str().as_bytes()).map_err(|_| Error::Keychain)?;
    let mut keychain = std::ptr::null_mut();
    check(unsafe { SecKeychainOpen(path.as_ptr(), &mut keychain) })?;
    if keychain.is_null() {
        return Err(Error::Keychain);
    }
    Ok(Some(unsafe {
        CFType::wrap_under_create_rule(keychain.cast())
    }))
}

fn identity(account: &str, keychain: Option<&CFType>) -> Pairs {
    let mut query = unsafe {
        vec![
            pair(
                kSecClass,
                CFString::wrap_under_get_rule(kSecClassGenericPassword),
            ),
            pair(kSecAttrService, CFString::new(KEYCHAIN_SERVICE)),
            pair(kSecAttrAccount, CFString::new(account)),
        ]
    };
    if let Some(keychain) = keychain {
        query.push(unsafe {
            pair(
                kSecMatchSearchList,
                CFArray::from_CFTypes(&[keychain.clone()]),
            )
        });
    }
    query
}

fn read_inner(account: &str) -> Result<String> {
    let keychain = test_keychain()?;
    let mut query = identity(account, keychain.as_ref());
    unsafe {
        query.push(pair(kSecReturnData, CFBoolean::true_value()));
        // A detached helper must fail offline instead of waiting forever on a hidden dialog.
        query.push(pair(
            kSecUseAuthenticationUI,
            CFString::wrap_under_get_rule(kSecUseAuthenticationUIFail),
        ));
    }
    let query = CFDictionary::from_CFType_pairs(&query);
    let mut result = std::ptr::null();
    check(unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut result) })?;
    if result.is_null() {
        return Err(Error::Keychain);
    }
    let result = unsafe { CFType::wrap_under_create_rule(result) };
    let data = result.downcast::<CFData>().ok_or(Error::Keychain)?;
    String::from_utf8(data.bytes().to_vec()).map_err(|_| Error::Keychain)
}

fn write_inner(account: &str, key: &str) -> Result<()> {
    let access = trusted_access()?;
    let keychain = test_keychain()?;
    let query = identity(account, keychain.as_ref());
    let mut add = identity(account, None);
    if let Some(keychain) = &keychain {
        add.push(unsafe { pair(kSecUseKeychain, keychain.clone()) });
    }
    unsafe {
        add.push(pair(kSecValueData, CFData::from_buffer(key.as_bytes())));
        add.push(pair(kSecAttrAccess, access));
        add.push(pair(
            kSecUseAuthenticationUI,
            CFString::wrap_under_get_rule(kSecUseAuthenticationUIFail),
        ));
    }
    let add = CFDictionary::from_CFType_pairs(&add);
    let status = unsafe { SecItemAdd(add.as_concrete_TypeRef(), std::ptr::null_mut()) };
    if status == errSecDuplicateItem {
        // Keep the existing ACL on rotation. Replacing it requests an ACL-owner prompt,
        // even for a trusted reader. Production updates require stable signing identity;
        // ad-hoc development rebuilds require reconnecting to recreate the entry.
        let mut query = query;
        query.push(unsafe {
            pair(
                kSecUseAuthenticationUI,
                CFString::wrap_under_get_rule(kSecUseAuthenticationUIFail),
            )
        });
        let query = CFDictionary::from_CFType_pairs(&query);
        let changes = CFDictionary::from_CFType_pairs(&[unsafe {
            pair(kSecValueData, CFData::from_buffer(key.as_bytes()))
        }]);
        check(unsafe { SecItemUpdate(query.as_concrete_TypeRef(), changes.as_concrete_TypeRef()) })
    } else {
        check(status)
    }
}

fn delete_inner(account: &str) -> Result<()> {
    let keychain = test_keychain()?;
    let mut query = identity(account, keychain.as_ref());
    query.push(unsafe {
        pair(
            kSecUseAuthenticationUI,
            CFString::wrap_under_get_rule(kSecUseAuthenticationUIFail),
        )
    });
    let query = CFDictionary::from_CFType_pairs(&query);
    match check(unsafe { SecItemDelete(query.as_concrete_TypeRef()) }) {
        Err(Error::MissingKey) => Ok(()),
        result => result,
    }
}

fn regular_executable(path: &Path) -> Result<PathBuf> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| Error::Keychain)?;
    if !meta.file_type().is_file() || meta.permissions().mode() & 0o111 == 0 {
        return Err(Error::Keychain);
    }
    path.canonicalize().map_err(|_| Error::Keychain)
}

fn trusted_paths(
    current: &Path,
    development: bool,
    override_engine: Option<&Path>,
) -> Result<Vec<PathBuf>> {
    let current = regular_executable(current)?;
    let parent = current.parent().ok_or(Error::Keychain)?;
    let mut paths = vec![current.clone()];
    let bundle = parent.parent().and_then(Path::parent);
    if parent.file_name().and_then(|s| s.to_str()) == Some("MacOS")
        && parent
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            == Some("Contents")
        && bundle.and_then(Path::file_name).and_then(|s| s.to_str()) == Some("Piton.app")
    {
        if !matches!(
            current.file_name().and_then(|s| s.to_str()),
            Some("piton" | "Piton Engine")
        ) {
            return Err(Error::Keychain);
        }
        for name in ["piton", "Piton Engine"] {
            let path = regular_executable(&parent.join(name))?;
            if path.parent() != Some(parent) {
                return Err(Error::Keychain);
            }
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    } else if development {
        // Source builds have two Cargo workspaces. Only this checkout's target
        // directories may supply the explicitly selected Piton engine.
        let repo = current
            .ancestors()
            .find(|p| p.join("crates/link/Cargo.toml").is_file());
        if let Some(repo) = repo {
            let candidate = override_engine
                .map(Path::to_path_buf)
                .unwrap_or_else(|| repo.join("target/debug/piton-engine"));
            if candidate.exists() {
                let engine = regular_executable(&candidate)?;
                if engine.file_name().and_then(|s| s.to_str()) != Some("piton-engine")
                    || !(engine.starts_with(repo.join("target"))
                        || engine.starts_with(repo.join("apps/zgx/target")))
                {
                    return Err(Error::Keychain);
                }
                if !paths.contains(&engine) {
                    paths.push(engine);
                }
            } else if override_engine.is_some() {
                return Err(Error::Keychain);
            }
        } else if override_engine.is_some() {
            return Err(Error::Keychain);
        }
    }
    Ok(paths)
}

fn trusted_access() -> Result<CFType> {
    let current = std::env::current_exe().map_err(|_| Error::Keychain)?;
    let override_engine = cfg!(debug_assertions)
        .then(|| std::env::var_os("PITON_LINK_ENGINE_EXECUTABLE"))
        .flatten()
        .map(PathBuf::from);
    let paths = trusted_paths(&current, cfg!(debug_assertions), override_engine.as_deref())?;
    let mut trusted = Vec::new();
    for path in paths {
        let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| Error::Keychain)?;
        let mut app = std::ptr::null();
        check(unsafe { SecTrustedApplicationCreateFromPath(path.as_ptr(), &mut app) })?;
        if app.is_null() {
            return Err(Error::Keychain);
        }
        trusted.push(unsafe { CFType::wrap_under_create_rule(app) });
    }
    // Always an explicit nonempty list. Never pass NULL or an empty allow-all list.
    if trusted.is_empty() {
        return Err(Error::Keychain);
    }
    let trusted = CFArray::from_CFTypes(&trusted);
    let description = CFString::new("Piton server link key");
    let mut access = std::ptr::null_mut();
    check(unsafe {
        SecAccessCreate(
            description.as_concrete_TypeRef(),
            trusted.as_concrete_TypeRef(),
            &mut access,
        )
    })?;
    if access.is_null() {
        return Err(Error::Keychain);
    }
    Ok(unsafe { CFType::wrap_under_create_rule(access.cast()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn executable(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"test executable fixture").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    #[test]
    fn packaged_acl_trusts_only_the_two_regular_piton_executables() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("Piton.app/Contents/MacOS");
        let app = parent.join("piton");
        let engine = parent.join("Piton Engine");
        executable(&app);
        executable(&engine);
        let paths = trusted_paths(&app, false, None).unwrap();
        assert_eq!(
            paths,
            vec![app.canonicalize().unwrap(), engine.canonicalize().unwrap()]
        );
        std::fs::remove_file(&engine).unwrap();
        std::os::unix::fs::symlink(&app, &engine).unwrap();
        assert!(trusted_paths(&app, false, None).is_err());
    }
    #[test]
    fn development_acl_rejects_external_or_misnamed_engine_overrides() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        let marker = repo.join("crates/link/Cargo.toml");
        std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
        std::fs::write(marker, "").unwrap();
        let app = repo.join("target/debug/examples/probe");
        let engine = repo.join("target/debug/piton-engine");
        executable(&app);
        executable(&engine);
        assert_eq!(trusted_paths(&app, true, Some(&engine)).unwrap().len(), 2);
        let external = root.path().join("external/piton-engine");
        executable(&external);
        assert!(trusted_paths(&app, true, Some(&external)).is_err());
        let other = repo.join("target/debug/unrelated-app");
        executable(&other);
        assert!(trusted_paths(&app, true, Some(&other)).is_err());
        // A release standalone process never uses a development override.
        assert_eq!(
            trusted_paths(&app, false, Some(&external)).unwrap().len(),
            1
        );
    }
}

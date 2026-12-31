//! Used by tools/release.ts:
//!   release-tool sign <file> <version>   writes <file>.sig (key: TAURI_SIGNING_PRIVATE_KEY,
//!                                        else CLUTCHBOARD_SIGNING_KEY or ~/.tauri/clutchboard.key)
//!   release-tool verify <release-dir>    checks latest.json and every installer it lists
//!   release-tool check-exe <exe>         fails without an icon or version resource, when it
//!                                        imports the VC++ runtime or holds a path of this user

use clutchboard_platform::{signing, updater};
use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["sign", file, version] => sign(Path::new(file), version),
        ["verify", dir] => verify(Path::new(dir)),
        ["check-exe", exe] => check_exe(Path::new(exe)),
        _ => Err("usage: release-tool sign <file> <version> | verify <dir> | check-exe <exe>".into()),
    };
    if let Err(error) = result {
        eprintln!("release-tool: {error}");
        std::process::exit(1);
    }
}

fn file_name(path: &Path) -> Result<&str, String> {
    path.file_name().and_then(|n| n.to_str()).ok_or_else(|| format!("bad file name: {}", path.display()))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn signing_key() -> Result<String, String> {
    if let Ok(key) = std::env::var("TAURI_SIGNING_PRIVATE_KEY")
        && !key.is_empty()
    {
        return Ok(key);
    }
    let path = match std::env::var_os("CLUTCHBOARD_SIGNING_KEY") {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(std::env::var_os("USERPROFILE").ok_or("no USERPROFILE")?).join(".tauri/clutchboard.key"),
    };
    std::fs::read_to_string(&path).map_err(|e| format!("signing key {}: {e}", path.display()))
}

fn sign(file: &Path, version: &str) -> Result<(), String> {
    let password = std::env::var("TAURI_SIGNING_PRIVATE_KEY_PASSWORD").unwrap_or_default();
    let signature = signing::sign(&read(file)?, &signing_key()?, &password, file_name(file)?, version)?;
    let out = PathBuf::from(format!("{}.sig", file.display()));
    clutchboard_platform::files::write_atomic(&out, signature.as_bytes())?;
    println!("signed {}", file.display());
    Ok(())
}

/// The built-in public key; CLUTCHBOARD_PUBKEY_FILE (a minisign public key) is for tests only.
fn public_key() -> Result<String, String> {
    match std::env::var_os("CLUTCHBOARD_PUBKEY_FILE") {
        Some(path) => {
            eprintln!("release-tool: verifying with a TEST public key");
            std::fs::read_to_string(path).map_err(|e| e.to_string())
        }
        None => Ok(updater::PUBLIC_KEY_FILE.into()),
    }
}

fn verify(dir: &Path) -> Result<(), String> {
    let feed: serde_json::Value = serde_json::from_slice(&read(&dir.join("latest.json"))?).map_err(|e| format!("latest.json: {e}"))?;
    let version = feed["version"].as_str().ok_or("latest.json has no version")?;
    let prefix = format!("{}v{version}/", updater::RELEASE_PREFIX);
    let key = public_key()?;
    for platform in updater::PLATFORMS {
        let asset = &feed["platforms"][platform];
        let name =
            asset["url"].as_str().and_then(|u| u.strip_prefix(&prefix)).filter(|n| !n.is_empty() && !n.contains(['/', '\\', ':'])).ok_or_else(|| format!("{platform}: URL must be {prefix}<file>"))?;
        let signature = asset["signature"].as_str().ok_or_else(|| format!("{platform}: no signature"))?;
        updater::verify(&read(&dir.join(name))?, signature, version, &key).map_err(|e| format!("{platform}: {e}"))?;
        println!("{platform}: {name} is signed for v{version}");
    }
    Ok(())
}

/// What must never ship: see [`check_resources`], [`check_imports`] and [`check_paths`].
fn check_exe(exe: &Path) -> Result<(), String> {
    check_resources(exe)?;
    let data = read(exe)?;
    check_imports(&data)?;
    let home = std::env::var("USERPROFILE").map_err(|_| "no USERPROFILE")?;
    let user = std::env::var("USERNAME").map_err(|_| "no USERNAME")?;
    check_paths(&data, &home, &user)
}

/// The VC++ runtime is not on a clean machine; `crt-static` keeps it inside the exe.
fn check_imports(data: &[u8]) -> Result<(), String> {
    let dlls = imports(data).ok_or("not a readable PE file")?;
    let runtime: Vec<&String> = dlls.iter().filter(|d| d.starts_with("vcruntime") || d.starts_with("msvcp")).collect();
    if runtime.is_empty() { Ok(()) } else { Err(format!("imports the VC++ runtime: {runtime:?}")) }
}

/// Lower-case names of the imported (also delay loaded) DLLs.
fn imports(data: &[u8]) -> Option<Vec<String>> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize);
    let pe = u32_at(0x3c)?;
    if data.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let optional = pe + 24;
    let directories = optional + if u16_at(optional)? == 0x20b { 112 } else { 96 };
    let sections = optional + usize::from(u16_at(pe + 20)?);
    let count = usize::from(u16_at(pe + 6)?);
    let offset = |rva: usize| {
        (0..count).map(|i| sections + i * 40).find_map(|s| {
            let (size, start, raw) = (u32_at(s + 16)?, u32_at(s + 12)?, u32_at(s + 20)?);
            (rva >= start && rva < start + size).then(|| raw + rva - start)
        })
    };
    let mut out = Vec::new();
    // (directory index, descriptor size, where the name's address is)
    for (index, size, name_at) in [(1, 20, 12), (13, 32, 4)] {
        let table = u32_at(directories + index * 8)?;
        if table == 0 {
            continue;
        }
        let mut entry = offset(table)?;
        while u32_at(entry + name_at)? != 0 {
            let name = data.get(offset(u32_at(entry + name_at)?)?..)?;
            out.push(String::from_utf8_lossy(&name[..name.iter().position(|&b| b == 0)?]).to_ascii_lowercase());
            entry += size;
        }
    }
    Some(out)
}

/// Build paths (panic locations, `__FILE__`, the PDB path) would publish the user's name. Looks
/// for the home folder and for the user name as a folder, in ASCII/UTF-8 and UTF-16.
fn check_paths(data: &[u8], home: &str, user: &str) -> Result<(), String> {
    // Case and slash direction don't matter in a Windows path.
    let fold = |bytes: &[u8]| bytes.iter().map(|b| if *b == b'/' { b'\\' } else { b.to_ascii_lowercase() }).collect::<Vec<u8>>();
    let folded = fold(data);
    let mut found = 0;
    for text in [home.trim_end_matches(['\\', '/']).to_owned(), format!("\\{user}\\")] {
        if text.len() < 3 {
            return Err("home folder or user name is empty".into());
        }
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        for needle in [fold(text.as_bytes()), fold(&wide)] {
            found += folded.windows(needle.len()).filter(|w| *w == needle).count();
        }
    }
    // The message leaves the name out: build logs get shared.
    if found == 0 { Ok(()) } else { Err(format!("the exe holds paths of this user ({found} matches): build it with tools/build.ts")) }
}

/// Shortcuts and the taskbar show a blank icon when the exe has none.
fn check_resources(exe: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{EnumResourceNamesW, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{RT_GROUP_ICON, RT_VERSION};

    unsafe extern "system" fn found(_: windows_sys::Win32::Foundation::HMODULE, _: *const u16, _: *const u16, out: isize) -> i32 {
        // SAFETY: `out` is the &mut bool passed below.
        unsafe { *(out as *mut bool) = true };
        0
    }

    let wide: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a zero-terminated path; the module is only read as data and freed.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE) };
    if module.is_null() {
        return Err(format!("cannot open {}", exe.display()));
    }
    let has = |kind| {
        let mut any = false;
        // SAFETY: the callback writes the bool, which outlives the call.
        unsafe { EnumResourceNamesW(module, kind, Some(found), &raw mut any as isize) };
        any
    };
    let (icon, version) = (has(RT_GROUP_ICON), has(RT_VERSION));
    // SAFETY: loaded above.
    unsafe { FreeLibrary(module) };
    match (icon, version) {
        (true, true) => Ok(()),
        _ => Err(format!("{}: icon resource {icon}, version resource {version}", exe.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_paths_are_found_in_any_form() {
        let check = |data: &[u8]| check_paths(data, r"C:\Users\Someone", "Someone");
        assert!(check(br"/cargo/registry/src/x.rs someone C:\Users\Public\x").is_ok());
        for bad in [r"c:/users/someone/.cargo/x.rs", r"D:\work\SOMEONE\x.pdb", r"C:\\Users\\Someone\\x"] {
            assert!(check(bad.as_bytes()).is_err(), "{bad}");
            let wide: Vec<u8> = bad.encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert!(check(&wide).is_err(), "UTF-16 {bad}");
        }
    }

    #[test]
    fn reads_the_import_table_of_a_real_exe() {
        let data = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert!(imports(&data).unwrap().iter().any(|d| d == "kernel32.dll"));
        assert!(imports(b"not a program").is_none());
    }
}

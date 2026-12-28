//! API keys, kept in Windows Credential Manager or the macOS Keychain (under "Kept: …") rather
//! than in settings.json, so they never land in a synced folder or a backup in plain text.

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
    };
    use windows::core::{HSTRING, PCWSTR, PWSTR};

    fn target(name: &str) -> HSTRING {
        HSTRING::from(format!("Kept: {name}"))
    }

    pub fn get(name: &str) -> Option<String> {
        let t = target(name);
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            CredReadW(PCWSTR(t.as_ptr()), CRED_TYPE_GENERIC, None, &mut p).ok()?;
            let c = &*p;
            let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec();
            CredFree(p as *const _);
            decode(&bytes).filter(|s| !s.is_empty())
        }
    }

    /// Kept writes UTF-8; cmdkey and some other tools write UTF-16.
    fn decode(b: &[u8]) -> Option<String> {
        if b.len() >= 2 && b.len().is_multiple_of(2) && b.iter().skip(1).step_by(2).all(|&x| x == 0) {
            return String::from_utf16(&b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()).ok();
        }
        String::from_utf8(b.to_vec()).ok()
    }

    pub fn set(name: &str, value: &str) -> Result<(), String> {
        let t = target(name);
        let user = HSTRING::from("Kept");
        let mut blob = value.as_bytes().to_vec();
        let cred = CREDENTIALW {
            Flags: Default::default(),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(t.as_ptr() as *mut u16),
            Comment: PWSTR::null(),
            LastWritten: FILETIME::default(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: PWSTR::null(),
            UserName: PWSTR(user.as_ptr() as *mut u16),
        };
        unsafe { CredWriteW(&cred, 0) }.map_err(|e| e.message().to_string())
    }

    pub fn remove(name: &str) {
        let t = target(name);
        unsafe {
            let _ = CredDeleteW(PCWSTR(t.as_ptr()), CRED_TYPE_GENERIC, None);
        }
    }
}

/// The Keychain on a Mac (generic passwords), through Rune's credential store.
#[cfg(not(windows))]
mod imp {
    use rune::credentials::Credentials;

    fn service(name: &str) -> String {
        format!("Kept: {name}")
    }

    pub fn get(name: &str) -> Option<String> {
        let found = Credentials::system().read(&service(name)).ok()??;
        String::from_utf8(found.secret().to_vec()).ok().filter(|s| !s.is_empty())
    }
    pub fn set(name: &str, value: &str) -> Result<(), String> {
        Credentials::system().write(&service(name), "Kept", value.as_bytes()).map_err(|e| e.to_string())
    }
    pub fn remove(name: &str) {
        let _ = Credentials::system().delete(&service(name));
    }
}

pub use imp::{get, remove, set};

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn keeps_and_forgets_a_key() {
        let name = "test key (safe to delete)";
        // A service account (as on CI) may have no credential store; nothing to check there.
        if super::set(name, "sk-test-\u{e9}1234").is_err() {
            return;
        }
        assert_eq!(super::get(name).as_deref(), Some("sk-test-\u{e9}1234"));
        super::remove(name);
        assert_eq!(super::get(name), None);
    }
}

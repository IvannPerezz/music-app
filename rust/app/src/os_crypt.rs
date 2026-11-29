//! `safeStorage` de Electron en Windows (el `os_crypt` de Chromium): AES-256-GCM con una clave que
//! vive en `<userData>/Local State` (`os_crypt.encrypted_key`, "DPAPI" + la clave protegida con
//! DPAPI del usuario). Texto cifrado: "v10" + nonce de 12 bytes + cifrado + etiqueta de 16.
//! (research/electron-to-tauri.md, §2.1.) Lo que cifra uno lo descifra el otro (ADR-018).

use std::path::Path;

use aes_gcm::aead::{Aead, KeyInit, OsRng};
use aes_gcm::{AeadCore, Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::{json, Value};

const PREFIX: &[u8] = b"v10";

fn dpapi(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` apunta a `data`, vivo durante la llamada; `out` lo rellena Windows con
    // memoria de LocalAlloc que se copia y se libera con LocalFree justo después.
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, None, None, None, None, 0, &mut out)
        } else {
            CryptUnprotectData(&input, None, None, None, None, 0, &mut out)
        };
        ok.ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut core::ffi::c_void)));
        Some(v)
    }
}

/// La clave de `Local State`. Si no hay, se crea (como Chromium la primera vez) y se guarda sin
/// tocar el resto del archivo.
fn key(user_data: &Path, create: bool) -> Option<Vec<u8>> {
    let file = user_data.join("Local State");
    let mut state: Value = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(json!({}));
    if let Some(enc) = state["os_crypt"]["encrypted_key"].as_str() {
        let raw = STANDARD.decode(enc).ok()?;
        return dpapi(raw.strip_prefix(b"DPAPI")?, false);
    }
    if !create {
        return None;
    }
    let k = Aes256Gcm::generate_key(OsRng).to_vec();
    let protected = dpapi(&k, true)?;
    let mut blob = b"DPAPI".to_vec();
    blob.extend(protected);
    if !state.is_object() {
        state = json!({});
    }
    if !state["os_crypt"].is_object() {
        state["os_crypt"] = json!({});
    }
    state["os_crypt"]["encrypted_key"] = json!(STANDARD.encode(blob));
    std::fs::create_dir_all(user_data).ok()?;
    std::fs::write(&file, state.to_string()).ok()?;
    Some(k)
}

/// `safeStorage.encryptString(s)`.
pub fn encrypt(user_data: &Path, s: &str) -> Option<Vec<u8>> {
    let k = key(user_data, true)?;
    let cipher = Aes256Gcm::new_from_slice(&k).ok()?;
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ct = cipher.encrypt(&nonce, s.as_bytes()).ok()?;
    let mut out = PREFIX.to_vec();
    out.extend_from_slice(&nonce);
    out.extend(ct);
    Some(out)
}

/// `safeStorage.decryptString(buf)`. `None` donde Electron lanza.
pub fn decrypt(user_data: &Path, buf: &[u8]) -> Option<String> {
    let body = buf.strip_prefix(PREFIX)?;
    if body.len() < 12 + 16 {
        return None;
    }
    let k = key(user_data, false)?;
    let cipher = Aes256Gcm::new_from_slice(&k).ok()?;
    let (nonce, ct) = body.split_at(12);
    let pt = cipher.decrypt(Nonce::from_slice(nonce), ct).ok()?;
    String::from_utf8(pt).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Con `BITCHORD_OSCRYPT_DIR`: descifra `electron.b64` (de safestorage-check.mjs) y deja
    /// `rust.b64` para que Electron lo descifre. Sin la variable no hace nada.
    #[test]
    fn electron_interop() {
        let Some(dir) = std::env::var_os("BITCHORD_OSCRYPT_DIR").map(std::path::PathBuf::from)
        else {
            return;
        };
        let from_electron = std::fs::read_to_string(dir.join("electron.b64")).unwrap_or_default();
        let bytes = STANDARD.decode(from_electron.trim()).unwrap_or_default();
        assert_eq!(decrypt(&dir, &bytes).as_deref(), Some("contraseña ñ 🎵"));
        let mine = encrypt(&dir, "desde Rust ✓").unwrap_or_default();
        let _ = std::fs::write(dir.join("rust.b64"), STANDARD.encode(mine));
    }

    #[test]
    fn roundtrip_and_local_state() {
        let dir = std::env::temp_dir().join(format!("bitchord-oscrypt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("Local State"), r#"{"otra":{"cosa":1}}"#);
        let c = encrypt(&dir, "contraseña ñ 🎵").unwrap_or_default();
        assert!(c.starts_with(b"v10"));
        assert_eq!(decrypt(&dir, &c).as_deref(), Some("contraseña ñ 🎵"));
        let st: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("Local State")).unwrap_or_default(),
        )
        .unwrap_or(Value::Null);
        assert_eq!(st["otra"]["cosa"], json!(1));
        assert!(decrypt(&dir, b"v10corto").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

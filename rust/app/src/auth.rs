//! La parte de `src/auth.js` que no es la ventana de login: la cookie de YouTube guardada en
//! `auth.bin` con `safeStorage` (aquí `os_crypt`, compatible, ADR-018).

use std::path::{Path, PathBuf};

use crate::os_crypt;

pub struct Auth {
    user_data: PathBuf,
    file: PathBuf,
}

impl Auth {
    pub fn new(user_data: &Path) -> Self {
        Self {
            user_data: user_data.to_path_buf(),
            file: user_data.join("auth.bin"),
        }
    }

    /// `loadCookie()`.
    pub fn load_cookie(&self) -> Option<String> {
        let buf = std::fs::read(&self.file).ok()?;
        os_crypt::decrypt(&self.user_data, &buf)
    }

    /// `saveCookie(cookie)`: sin cookie, borra el archivo.
    pub fn save_cookie(&self, cookie: Option<&str>) -> Result<(), String> {
        match cookie.filter(|c| !c.is_empty()) {
            None => {
                let _ = std::fs::remove_file(&self.file);
                Ok(())
            }
            Some(c) => {
                let data = os_crypt::encrypt(&self.user_data, c).ok_or(
                    "Error while encrypting the text provided to safeStorage.encryptString.",
                )?;
                std::fs::write(&self.file, data).map_err(|e| e.to_string())
            }
        }
    }
}

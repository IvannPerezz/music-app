//! `path.win32` de Node para lo que usan los ports: `join`, `resolve`, `basename`, `extname`.
//! Trabaja con cadenas, como Node, para que las rutas (y los ids que salen de ellas) sean las
//! mismas byte a byte.

const SEP: char = '\\';

fn is_sep(c: char) -> bool {
    c == '\\' || c == '/'
}

/// Raíz de una ruta de Windows: `C:\`, `C:`, `\\servidor\recurso\` o `\`. Devuelve
/// (raíz normalizada, si es absoluta, resto).
fn split_root(p: &str) -> (String, bool, &str) {
    let b = p.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        let drive = &p[..2];
        if b.len() >= 3 && is_sep(b[2] as char) {
            return (format!("{drive}{SEP}"), true, &p[3..]);
        }
        return (drive.to_owned(), false, &p[2..]);
    }
    if b.len() >= 2 && is_sep(b[0] as char) && is_sep(b[1] as char) {
        // UNC: \\servidor\recurso
        let rest = &p[2..];
        let mut parts = rest.splitn(3, is_sep);
        let server = parts.next().unwrap_or_default();
        let share = parts.next().unwrap_or_default();
        let tail = parts.next().unwrap_or_default();
        if !server.is_empty() && !share.is_empty() {
            return (format!("{SEP}{SEP}{server}{SEP}{share}{SEP}"), true, tail);
        }
    }
    if b.first().is_some_and(|c| is_sep(*c as char)) {
        return (SEP.to_string(), true, &p[1..]);
    }
    (String::new(), false, p)
}

/// `normalizeString`: quita `.`, resuelve `..`, junta separadores.
fn normalize_parts(rest: &str, absolute: bool) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for seg in rest.split(is_sep) {
        match seg {
            "" | "." => {}
            ".." => {
                if out.last().is_some_and(|l| *l != "..") {
                    out.pop();
                } else if !absolute {
                    out.push("..");
                }
            }
            s => out.push(s),
        }
    }
    out
}

/// `path.win32.normalize(p)`.
pub fn normalize(p: &str) -> String {
    if p.is_empty() {
        return ".".into();
    }
    let (root, absolute, rest) = split_root(p);
    let trailing =
        rest.ends_with(is_sep) || (rest.is_empty() && p.ends_with(is_sep) && root.is_empty());
    let parts = normalize_parts(rest, absolute);
    let mut tail = parts.join(&SEP.to_string());
    if tail.is_empty() && !absolute {
        tail = ".".into();
    }
    if !tail.is_empty() && trailing && tail != "." {
        tail.push(SEP);
    }
    format!("{root}{tail}")
}

/// `path.win32.join(...parts)`.
pub fn join(parts: &[&str]) -> String {
    let joined: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    if joined.is_empty() {
        return ".".into();
    }
    normalize(&joined.join("\\"))
}

/// `path.win32.resolve(p)` para una ruta absoluta (las de las carpetas siempre lo son); una
/// relativa se resuelve contra el directorio actual.
pub fn resolve(p: &str) -> String {
    let (root, absolute, rest) = split_root(p);
    if !absolute {
        let cwd = std::env::current_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        return resolve(&format!("{cwd}\\{p}"));
    }
    let parts = normalize_parts(rest, true);
    format!("{root}{}", parts.join("\\"))
}

/// `path.win32.basename(p, ext)`.
pub fn basename(p: &str, ext: Option<&str>) -> String {
    let (_, _, rest) = split_root(p);
    let trimmed = rest.trim_end_matches(is_sep);
    let base = trimmed.rsplit(is_sep).next().unwrap_or_default();
    match ext {
        Some(e) if !e.is_empty() && base != e && base.ends_with(e) => {
            base[..base.len() - e.len()].to_owned()
        }
        _ => base.to_owned(),
    }
}

/// `path.win32.extname(p)`: desde el último punto del nombre, sin contar los puntos iniciales.
pub fn extname(p: &str) -> String {
    let base = basename(p, None);
    let lead = base.len() - base.trim_start_matches('.').len();
    match base[lead..].rfind('.') {
        Some(i) => base[lead + i..].to_owned(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_node_win32() {
        assert_eq!(join(&["C:\\Música\\", "a.flac"]), "C:\\Música\\a.flac");
        assert_eq!(join(&["C:/x/./y/../z", "b"]), "C:\\x\\z\\b");
        assert_eq!(resolve("C:\\a\\b\\"), "C:\\a\\b");
        assert_eq!(resolve("C:\\a\\..\\..\\b"), "C:\\b");
        assert_eq!(resolve("C:\\"), "C:\\");
        assert_eq!(
            basename("C:\\a\\Grabación 2.wav", Some(".wav")),
            "Grabación 2"
        );
        assert_eq!(basename("C:\\a\\x\\", None), "x");
        assert_eq!(extname("C:\\a\\10 Final.FLAC"), ".FLAC");
        assert_eq!(extname("C:\\a\\.oculto"), "");
        assert_eq!(extname("C:\\a\\.x.flac"), ".flac");
        assert_eq!(extname("C:\\a\\nombre."), ".");
        assert_eq!(extname("C:\\a\\sin"), "");
    }
}

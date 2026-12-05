use std::path::Path;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_path(path: &Path) -> Vec<u16> {
    let text = path.to_string_lossy().to_string();
    if path.is_absolute() && text.len() >= 240 {
        if let Some(rest) = text.strip_prefix(r"\\") {
            return wide(&format!(r"\\?\UNC\{rest}"));
        }
        if !text.starts_with(r"\\?\") {
            return wide(&format!(r"\\?\{text}"));
        }
    }
    wide(&text)
}

pub fn from_wide(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|char| *char == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

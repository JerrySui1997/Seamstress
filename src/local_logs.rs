use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

const FILE_LIMIT: u64 = 5 * 1024 * 1024;
const MESSAGE_LIMIT: usize = 16 * 1024;
static LOG_LOCK: Mutex<()> = Mutex::new(());
fn bounded(text: &str, limit: usize) -> &str {
    let mut end = text.len().min(limit);
    while !text.is_char_boundary(end) {
        end -= 1
    }
    &text[..end]
}

/// Removes credentials and raw pixel fields from bounded diagnostic text.
pub fn redact(message: &str) -> String {
    let truncated = message.len() > MESSAGE_LIMIT;
    let message = bounded(message, MESSAGE_LIMIT);
    let lower = message.to_ascii_lowercase();
    let bytes = message.as_bytes();
    let keys = [
        "authorization",
        "session_token",
        "access_token",
        "refresh_token",
        "sessiontoken",
        "api_key",
        "pixel_payload",
        "pixels_base64",
        "pixel_data",
        "image_base64",
        "rgba_base64",
        "pixels",
        "rgba",
        "data",
        "token",
    ];
    let mut result = String::with_capacity(message.len());
    let mut cursor = 0;
    while cursor < bytes.len() {
        // Local bridge sessions use 64 hexadecimal characters. Also protect bare values.
        if bytes[cursor].is_ascii_hexdigit()
            && (cursor == 0 || !bytes[cursor - 1].is_ascii_alphanumeric())
        {
            let mut end = cursor;
            while bytes.get(end).is_some_and(|b| b.is_ascii_hexdigit()) {
                end += 1
            }
            if end - cursor == 64 && !bytes.get(end).is_some_and(|b| b.is_ascii_alphanumeric()) {
                result.push_str("[REDACTED]");
                cursor = end;
                continue;
            }
        }
        let matched = keys.iter().find(|key| {
            lower[cursor..].starts_with(**key)
                && (cursor == 0
                    || !bytes[cursor - 1].is_ascii_alphanumeric() && bytes[cursor - 1] != b'_')
        });
        if let Some(key) = matched {
            let key_end = cursor + key.len();
            let mut value_start = key_end;
            // Support plain key=value and JSON "key": value.
            if bytes.get(value_start) == Some(&b'"') || bytes.get(value_start) == Some(&b'\'') {
                value_start += 1
            }
            while bytes
                .get(value_start)
                .is_some_and(|b| b.is_ascii_whitespace())
            {
                value_start += 1
            }
            if bytes
                .get(value_start)
                .is_some_and(|b| *b == b':' || *b == b'=')
            {
                value_start += 1;
                while bytes
                    .get(value_start)
                    .is_some_and(|b| b.is_ascii_whitespace())
                {
                    value_start += 1
                }
                let mut end = value_start;
                if bytes.get(end).is_some_and(|b| *b == b'"' || *b == b'\'') {
                    let quote = bytes[end];
                    end += 1;
                    while end < bytes.len() {
                        if bytes[end] == b'\\' {
                            end = (end + 2).min(bytes.len())
                        } else if bytes[end] == quote {
                            end += 1;
                            break;
                        } else {
                            end += 1
                        }
                    }
                } else if bytes.get(end).is_some_and(|b| *b == b'[' || *b == b'{') {
                    let mut containers = Vec::new();
                    let mut quote = None;
                    while end < bytes.len() {
                        let byte = bytes[end];
                        if let Some(delimiter) = quote {
                            if byte == b'\\' {
                                end = (end + 2).min(bytes.len());
                                continue;
                            }
                            if byte == delimiter {
                                quote = None;
                            }
                        } else {
                            match byte {
                                b'"' | b'\'' => quote = Some(byte),
                                b'[' => containers.push(b']'),
                                b'{' => containers.push(b'}'),
                                b']' | b'}' => {
                                    if containers.pop() != Some(byte) {
                                        // Malformed structures have no safe visible suffix.
                                        end = bytes.len();
                                        break;
                                    }
                                    if containers.is_empty() {
                                        end += 1;
                                        break;
                                    }
                                }
                                _ => {}
                            }
                        }
                        end += 1;
                    }
                } else {
                    if *key == "authorization" && lower[end..].starts_with("bearer ") {
                        end += 7
                    }
                    while end < bytes.len()
                        && !bytes[end].is_ascii_whitespace()
                        && ![b',', b';', b'}'].contains(&bytes[end])
                    {
                        end += 1
                    }
                }
                result.push_str(&message[cursor..value_start]);
                result.push_str("[REDACTED]");
                cursor = end;
                continue;
            }
        }
        let character = message[cursor..].chars().next().unwrap();
        result.push(character);
        cursor += character.len_utf8();
    }
    if truncated {
        result.push_str(" [truncated]");
    }
    result
}

pub fn write(root: &Path, level: &str, message: &str) -> Result<(), String> {
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let level: String = level
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(16)
        .collect();
    let sanitized = redact(message).replace(['\n', '\r'], " ");
    let line = format!("{seconds} {level} {sanitized}\n");
    let active = root.join("texture-workshop.log");
    if fs::metadata(&active).map(|m| m.len()).unwrap_or(0) + line.len() as u64 > FILE_LIMIT {
        let oldest = root.join("texture-workshop.4.log");
        if oldest.exists() {
            fs::remove_file(&oldest).map_err(|e| e.to_string())?
        }
        for index in (1..4).rev() {
            let previous = root.join(format!("texture-workshop.{index}.log"));
            if previous.exists() {
                fs::rename(
                    &previous,
                    root.join(format!("texture-workshop.{}.log", index + 1)),
                )
                .map_err(|e| e.to_string())?
            }
        }
        if active.exists() {
            fs::rename(&active, root.join("texture-workshop.1.log")).map_err(|e| e.to_string())?
        }
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&active)
        .map_err(|e| e.to_string())?;
    file.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

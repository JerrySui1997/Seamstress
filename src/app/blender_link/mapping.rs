//! Immutable pagefile-backed frames. A mapping name is disclosed only after
//! every plane is written. A Blender reader may retain its view across updates.
use crate::app::live_frames::{LiveMap, MAX_FRAME_BYTES};
use serde_json::{Value, json};

pub(super) struct Frame {
    pub metadata: Value,
    #[cfg(windows)]
    _mapping: std::os::windows::io::OwnedHandle,
}

#[cfg(windows)]
pub(super) fn publish(
    maps: Vec<LiveMap>,
    revision: u64,
    preview: bool,
    provisional: bool,
) -> Result<Frame, String> {
    use sha2::{Digest, Sha256};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, INVALID_HANDLE_VALUE},
        System::Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile,
        },
    };
    let total = maps
        .iter()
        .try_fold(0usize, |sum, m| sum.checked_add(m.bytes.len()))
        .filter(|n| (1..=MAX_FRAME_BYTES).contains(n))
        .ok_or("Invalid live frame size")?;
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).map_err(|e| e.to_string())?;
    let name = format!("Local\\Seamstress-{:032x}", u128::from_le_bytes(nonce));
    let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
    // Windows owns the pages and the default DACL. Never open an existing
    // object for writing. The only writer drops its view before publication.
    let raw = unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            std::ptr::null(),
            PAGE_READWRITE,
            0,
            total as u32,
            wide.as_ptr(),
        )
    };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let existed = unsafe { GetLastError() == ERROR_ALREADY_EXISTS };
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    if existed {
        return Err("Shared mapping name already in use".into());
    }
    let view = unsafe { MapViewOfFile(handle.as_raw_handle(), FILE_MAP_WRITE, 0, 0, total) };
    if view.Value.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let mut offset = 0;
    let mut planes = Vec::with_capacity(maps.len());
    for map in maps {
        let length = map.bytes.len();
        // Each range is disjoint and their checked sum equals the view length.
        unsafe {
            std::ptr::copy_nonoverlapping(
                map.bytes.as_ptr(),
                view.Value.cast::<u8>().add(offset),
                length,
            )
        };
        planes.push(
            json!({"set_id":map.set_id, "channel":map.channel, "width":map.width,
            "height":map.height, "encoding":map.encoding, "offset":offset, "length":length,
            "height_range_metres":map.height_range_metres,
            "content_hash":format!("{:x}",Sha256::digest(&map.bytes))}),
        );
        offset += length;
    }
    unsafe { UnmapViewOfFile(view) };
    Ok(Frame {
        metadata: json!({"revision":revision, "quality": if preview || provisional {"preview"} else {"full"},
            "refined":!preview,"provisional":provisional,
            "mapping":name,"byte_length":total,"maps":planes}),
        _mapping: handle,
    })
}

#[cfg(not(windows))]
pub(super) fn publish(_: Vec<LiveMap>, _: u64, _: bool, _: bool) -> Result<Frame, String> {
    Err("Blender Live Link requires Windows shared memory".into())
}

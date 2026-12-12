//! 调用局部的 UTF-8 暂存。不能跨宿主回调借用 TLS、共享暂存区或 UE 容器内存。

use std::ffi::{CStr, CString, c_char};
use std::ptr;

use super::{MAX_PARAMS, reuse};

const INLINE_INPUT: usize = 192;
const INLINE_NAMES: usize = 512;
const FIRST_READ: i32 = 64;

/// One scratch per call or batch, never shared across recursive invocations.
pub(super) struct Utf8Scratch {
    inline: [u8; INLINE_INPUT],
    overflow: Vec<u8>,
}

impl Default for Utf8Scratch {
    fn default() -> Self {
        Self {
            inline: [0; INLINE_INPUT],
            overflow: Vec::new(),
        }
    }
}

impl Utf8Scratch {
    pub(super) fn encode(&mut self, text: &str) -> Option<&CStr> {
        let len = text.len().checked_add(1)?;
        let bytes = if len <= INLINE_INPUT {
            &mut self.inline[..len]
        } else {
            self.overflow.clear();
            self.overflow.try_reserve(len).ok()?;
            self.overflow.extend_from_slice(text.as_bytes());
            self.overflow.push(0);
            return CStr::from_bytes_with_nul(&self.overflow).ok();
        };
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        bytes[text.len()] = 0;
        CStr::from_bytes_with_nul(bytes).ok()
    }
}

/// Short input still needs a terminator and must reject embedded NULs.
pub(super) fn with_utf8<R>(value: &str, call: impl FnOnce(&CStr) -> R) -> Option<R> {
    if reuse::enabled() && value.len() < INLINE_INPUT {
        return Some(call(Utf8Scratch::default().encode(value)?));
    }
    Some(call(&CString::new(value).ok()?))
}

/// V1 borrows the entire pointer vector at once. Finalize storage *before*
/// deriving pointers; no pointer may outlive the synchronous describe call.
pub(super) fn with_names<R>(
    names: &[&str],
    call: impl FnOnce(*const *const c_char) -> R,
) -> Option<R> {
    if names.len() > MAX_PARAMS {
        return None;
    }
    let mut pointers = [ptr::null(); MAX_PARAMS];
    if !reuse::enabled() {
        let strings =
            names.iter().map(|name| CString::new(*name)).collect::<Result<Vec<_>, _>>().ok()?;
        for (pointer, name) in pointers.iter_mut().zip(&strings) {
            *pointer = name.as_ptr();
        }
        return Some(call(pointers.as_ptr()));
    }

    let len = names.iter().try_fold(names.len(), |len, name| len.checked_add(name.len()))?;
    let mut inline = [0; INLINE_NAMES];
    let mut heap = Vec::new();
    let bytes: &mut [u8] = if len <= INLINE_NAMES {
        &mut inline[..len]
    } else {
        heap.try_reserve_exact(len).ok()?;
        heap.resize(len, 0);
        &mut heap
    };
    let mut cursor = 0;
    for name in names {
        if name.as_bytes().contains(&0) {
            return None;
        }
        bytes[cursor..cursor + name.len()].copy_from_slice(name.as_bytes());
        cursor += name.len() + 1;
    }
    cursor = 0;
    for (pointer, name) in pointers.iter_mut().zip(names) {
        *pointer = bytes[cursor..].as_ptr().cast();
        cursor += name.len() + 1;
    }
    Some(call(pointers.as_ptr()))
}

/// Frame readers report the required byte count, excluding NUL, and write only
/// when capacity is strictly larger. Read short values into their final owned
/// allocation. A long value gets at most one retry, never after retirement.
pub(super) fn read_utf8(
    current: impl Fn() -> bool,
    read: impl Fn(*mut c_char, i32) -> i32,
) -> Option<String> {
    let first = if reuse::enabled() {
        FIRST_READ
    } else {
        0
    };
    let mut bytes = vec![0u8; first as usize];
    let out = if first == 0 {
        ptr::null_mut()
    } else {
        // An allocation has intervened since the caller's live-frame check.
        if !current() {
            return None;
        }
        bytes.as_mut_ptr().cast()
    };
    let mut written = read(out, first);
    if written < 0 {
        return None;
    }
    if written >= first {
        let capacity = written.checked_add(1)?;
        if !current() {
            return None;
        }
        bytes.clear();
        bytes.try_reserve_exact(capacity as usize).ok()?;
        bytes.resize(capacity as usize, 0);
        if !current() {
            return None;
        }
        written = read(bytes.as_mut_ptr().cast(), capacity);
        if !(0..capacity).contains(&written) {
            return None;
        }
    }
    if !current() {
        return None;
    }
    bytes.truncate(written as usize);
    String::from_utf8(bytes).ok()
}

//! 调用局部的 UTF-8 暂存。不能跨宿主回调借用 TLS、共享暂存区或 UE 容器内存。

use std::ffi::{CStr, CString, c_char};
use std::ptr;

use super::{MAX_PARAMS, reuse};

const INLINE_INPUT: usize = 192;
const INLINE_NAMES: usize = 512;
const FIRST_READ: i32 = 64;
const FIRST_READ_BYTES: usize = FIRST_READ as usize;

/// 编组暂存的累积观测。
///
/// 只统计**当前线程**在本模块 `marshal` 辅助函数内显式分配的暂存与逐字节拷贝；
/// 不包含宿主帧、UE 容器或其它模块的分配。它不是整次调用的总分配量，也不是
/// 性能结论，只能用于同一线程、同一区间的差值和回归观察。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarshalStats {
    pub allocations: u64,
    pub bytes_copied: u64,
}

thread_local! {
    static COUNTERS: std::cell::Cell<MarshalStats> = const { std::cell::Cell::new(MarshalStats {
        allocations: 0,
        bytes_copied: 0,
    }) };
}

/// 读取当前线程的编组计数；计数器不清零，调用方在计时区间外取差值。
#[must_use]
pub fn stats() -> MarshalStats {
    COUNTERS.with(std::cell::Cell::get)
}

fn note_allocation() {
    COUNTERS.with(|cell| {
        let mut stats = cell.get();
        stats.allocations = stats.allocations.saturating_add(1);
        cell.set(stats);
    });
}

fn note_copied(bytes: usize) {
    COUNTERS.with(|cell| {
        let mut stats = cell.get();
        stats.bytes_copied = stats.bytes_copied.saturating_add(bytes as u64);
        cell.set(stats);
    });
}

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
            note_allocation();
            self.overflow.extend_from_slice(text.as_bytes());
            self.overflow.push(0);
            note_copied(text.len());
            return CStr::from_bytes_with_nul(&self.overflow).ok();
        };
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        bytes[text.len()] = 0;
        note_copied(text.len());
        CStr::from_bytes_with_nul(bytes).ok()
    }
}

/// Short input still needs a terminator and must reject embedded NULs.
pub(super) fn with_utf8<R>(value: &str, call: impl FnOnce(&CStr) -> R) -> Option<R> {
    if value.is_empty() {
        // 空值直接复用静态 NUL 终止串，启用与关闭局部暂存时都不分配。
        return Some(call(c""));
    }
    if reuse::enabled() && value.len() < INLINE_INPUT {
        return Some(call(Utf8Scratch::default().encode(value)?));
    }
    let value = CString::new(value).ok()?;
    note_allocation();
    note_copied(value.as_bytes().len());
    Some(call(&value))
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
        // 一个指针表分配（非空时），加上每个 CString 自身的字节分配。
        if !strings.is_empty() {
            note_allocation();
        }
        for name in &strings {
            note_allocation();
            note_copied(name.as_bytes().len());
        }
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
        note_allocation();
        heap.resize(len, 0);
        &mut heap
    };
    let mut cursor = 0;
    for name in names {
        if name.as_bytes().contains(&0) {
            return None;
        }
        bytes[cursor..cursor + name.len()].copy_from_slice(name.as_bytes());
        note_copied(name.len());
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
    // 启用局部暂存时先在栈上探测：短值与空值都不需要堆上的探测缓冲区。
    let mut probe = [0u8; FIRST_READ_BYTES];
    let out = if first == 0 {
        ptr::null_mut()
    } else {
        // 调用方的存活检查之后可能发生过重入；首次读取前再确认。
        if !current() {
            return None;
        }
        probe.as_mut_ptr().cast()
    };
    let mut written = read(out, first);
    if written < 0 {
        return None;
    }
    if written == 0 {
        // 空值（含未启用局部暂存时的探测读取）只需确认帧仍存活，
        // 不分配探测缓冲区或字符串存储。
        return current().then(String::new);
    }
    if written < first {
        if !current() {
            return None;
        }
        let text = std::str::from_utf8(&probe[..written as usize]).ok()?;
        note_allocation();
        note_copied(written as usize);
        return Some(String::from(text));
    }
    let capacity = written.checked_add(1)?;
    if !current() {
        return None;
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(capacity as usize).ok()?;
    note_allocation();
    bytes.resize(capacity as usize, 0);
    if !current() {
        return None;
    }
    written = read(bytes.as_mut_ptr().cast(), capacity);
    if !(0..capacity).contains(&written) {
        return None;
    }
    if !current() {
        return None;
    }
    note_copied(written as usize);
    bytes.truncate(written as usize);
    String::from_utf8(bytes).ok()
}

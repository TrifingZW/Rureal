//! Exercise the public forward path with the same synchronous host in both modes.

use super::*;
use binds::delegate_test_support::{DelegateTestBinds, with_bindings};
use std::cell::RefCell;
use std::ffi::CStr;
use std::sync::LazyLock;

#[derive(Default)]
struct Host {
    generation: u64,
    worker: bool,
    descriptions: usize,
    invalidate_on_describe: bool,
    misalign: bool,
    storage: Option<Box<[u64; 2]>>,
    id: u64,
    releases: usize,
    wrong_leaf: bool,
    resizes: usize,
    writes: Vec<String>,
    retire_on_write: bool,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::default());
}

fn signature() -> *mut c_void {
    ptr::dangling_mut::<u64>().cast()
}

unsafe extern "C" fn game_thread() -> bool {
    HOST.with_borrow(|h| !h.worker)
}

unsafe extern "C" fn generation() -> u64 {
    HOST.with_borrow(|h| h.generation)
}

unsafe extern "C" fn find_class(_: *const c_char) -> *mut c_void {
    signature()
}

unsafe extern "C" fn find_function(_: *mut c_void, _: *const c_char) -> *mut c_void {
    signature()
}

unsafe extern "C" fn flags(_: *mut c_void, _: *const c_char) -> u32 {
    PARAM_FLAG_FOUND
}

unsafe extern "C" fn describe(
    function: *const c_void,
    names: *const *const c_char,
    count: i32,
    out: *mut i32,
) -> i32 {
    HOST.with_borrow_mut(|h| {
        h.descriptions += 1;
        if h.invalidate_on_describe {
            h.generation += 1;
            h.invalidate_on_describe = false;
        }
    });
    if function != signature().cast_const() || count != 2 {
        return -1;
    }
    // SAFETY: The named protocol supplies two terminated names and five output words.
    unsafe {
        if CStr::from_ptr(*names) != c"AB" || CStr::from_ptr(*names.add(1)) != c"C" {
            return -3;
        }
        out.cast::<[i32; 5]>().write([16, 8, -1, 0, 8]);
    }
    0
}

unsafe extern "C" fn create(
    function: *const c_void,
    size: i32,
    alignment: i32,
    id: *mut u64,
) -> *mut c_void {
    HOST.with_borrow_mut(|h| {
        if h.storage.is_some()
            || function != signature().cast_const()
            || (size, alignment) != (16, 8)
        {
            return ptr::null_mut();
        }
        h.id += 1;
        // SAFETY: The frame protocol requires a writable ID output.
        unsafe { id.write(h.id) };
        let base = h.storage.insert(Box::new([0; 2])).as_mut_ptr().cast::<u8>();
        base.wrapping_add(h.misalign as usize).cast()
    })
}

unsafe extern "C" fn release(id: u64) {
    HOST.with_borrow_mut(|h| {
        if id == h.id {
            h.storage = None;
            h.releases += 1;
        }
    });
}

unsafe extern "C" fn live(id: u64, address: *const c_void, function: *const c_void) -> i32 {
    HOST.with_borrow(|h| {
        i32::from(
            id == h.id
                && function == signature().cast_const()
                && h.storage.as_ref().is_some_and(|s| {
                    s.as_ptr().cast::<u8>().wrapping_add(h.misalign as usize).cast::<c_void>()
                        == address
                }),
        )
    })
}

unsafe extern "C" fn width(_: u64, _: *const c_void, _: i32, _: i32) -> i32 {
    0
}

unsafe extern "C" fn container_match(
    id: u64,
    params: *const c_void,
    index: i32,
    kind: i32,
    first: i32,
    second: i32,
) -> i32 {
    // SAFETY: The mock compares identity only.
    let current = unsafe { live(id, params, signature()) } == 1;
    i32::from(
        current
            && index == 0
            && !HOST.with_borrow(|h| h.wrong_leaf)
            && (kind as u32, first as u32, second)
                == (sys::SCRIPT_TYPE_ARRAY, sys::SCRIPT_TYPE_STRING, 0),
    )
}

unsafe extern "C" fn resize(_: *mut u8, _: *mut c_void, index: i32, len: i32) -> bool {
    HOST.with_borrow_mut(|h| {
        h.resizes += 1;
        h.writes.clear();
    });
    index == 0 && len >= 0
}

unsafe extern "C" fn set_string(
    _: *mut u8,
    _: *mut c_void,
    _: i32,
    entry: i32,
    text: *const c_char,
) -> bool {
    // SAFETY: The input is borrowed only until this callback returns.
    let text = unsafe { CStr::from_ptr(text) };
    let Ok(value) = text.to_str() else {
        return false;
    };
    HOST.with_borrow_mut(|h| {
        if entry as usize != h.writes.len() {
            return false;
        }
        h.writes.push(value.to_owned());
        if h.retire_on_write {
            h.storage = None;
        }
        true
    })
}

static BINDS: LazyLock<DelegateTestBinds> = LazyLock::new(|| {
    let mut reflection = ReflectionBinds::unused_for_test();
    reflection.is_game_thread = game_thread;
    reflection.get_reflection_generation = generation;
    reflection.find_class = find_class;
    reflection.find_function = find_function;
    reflection.get_param_flags = Some(flags);
    reflection.resize_param_array = resize;
    reflection.set_param_array_string = set_string;
    DelegateTestBinds {
        reflection,
        describe,
        owned: binds::OwnedCallFrameBinds {
            create,
            release,
            live,
            slot_width: width,
        },
        container_match,
    }
});

#[test]
fn checked_forward_cache_and_string_batches_preserve_host_guards() {
    with_bindings(&BINDS, || {
        for enabled in [false, true] {
            reuse::with_mode(enabled, || {
                HOST.set(Host {
                    generation: 701,
                    ..Host::default()
                });
                let resolve = |names: &[&str], directions: &[u8]| {
                    FunctionLayout::resolve_with_directions(
                        "FrameReuseFixture",
                        "Array",
                        names,
                        directions,
                    )
                };
                let before = frame_reuse_stats();
                assert_eq!(before.is_some(), enabled);
                let layout = resolve(&[&String::from("AB"), "C"], &[0, 0]).unwrap();
                assert_eq!(resolve(&["AB", "C"], &[0, 0]).unwrap().offset(1), 8);
                assert_eq!(HOST.with_borrow(|h| h.descriptions), 1);
                if let Some(before) = before {
                    let after = frame_reuse_stats().unwrap();
                    assert_eq!(after.layout_hits - before.layout_hits, 1);
                    assert_eq!(after.layout_misses - before.layout_misses, 1);
                }
                HOST.with_borrow_mut(|h| h.worker = true);
                assert!(resolve(&["AB", "C"], &[0, 0]).is_none());
                assert!(CallBuffer::new(&layout).is_none());
                HOST.with_borrow_mut(|h| {
                    h.worker = false;
                    h.generation = 0;
                });
                assert!(resolve(&["AB", "C"], &[0, 0]).is_none());
                HOST.with_borrow_mut(|h| h.generation = 701);
                assert!(resolve(&["C", "AB"], &[0, 0]).is_none());
                assert!(resolve(&["A", "BC"], &[0, 0]).is_none());
                assert!(resolve(&["AB", "C"], &[0, 1]).is_none());
                HOST.with_borrow_mut(|h| h.misalign = true);
                assert!(CallBuffer::new(&layout).is_none());
                assert_eq!(HOST.with_borrow(|h| h.releases), 1);
                HOST.with_borrow_mut(|h| h.misalign = false);
                {
                    let mut frame = CallBuffer::new(&layout).unwrap();
                    HOST.with_borrow_mut(|h| h.wrong_leaf = true);
                    assert!(!frame.set_param_string_array(0, &[]));
                    HOST.with_borrow_mut(|h| h.wrong_leaf = false);
                    assert!(!frame.set_param_string_array(usize::MAX, &[]));
                    assert!(!frame.set_param_string_array(0, &["ok".into(), "x\0y".into()]));
                    assert_eq!(HOST.with_borrow(|h| h.resizes), 0);
                    assert!(frame.set_param_string_array(0, &[]));
                    let values = ["测".repeat(512), "短".into(), "".into(), "β".repeat(200)];
                    assert!(frame.set_param_string_array(0, &values));
                    HOST.with_borrow(|h| assert_eq!(h.writes.as_slice(), &values));
                    HOST.with_borrow_mut(|h| h.retire_on_write = true);
                    assert!(!frame.set_param_string_array(0, &values));
                    assert_eq!(HOST.with_borrow(|h| h.writes.len()), 1);
                    assert!(!frame.return_readable(&layout));
                }
                HOST.with_borrow_mut(|h| {
                    h.generation += 1;
                    h.invalidate_on_describe = true;
                });
                assert!(CallBuffer::new(&layout).is_none());
                assert!(resolve(&["AB", "C"], &[0, 0]).is_none());
                let fresh = resolve(&["AB", "C"], &[0, 0]).unwrap();
                assert_eq!(fresh.generation, 703);
            });
        }
    });
}

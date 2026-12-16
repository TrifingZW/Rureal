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
    numbers: Vec<(i32, u32, f64)>,
    bits: Vec<(i32, u32, u64)>,
    objects: Vec<(i32, u64)>,
    number_reads: Option<Vec<f64>>,
    bits_reads: Option<Vec<u64>>,
    object_reads: Option<Vec<u64>>,
    fail_number_entry: Option<i32>,
    fail_bits_entry: Option<i32>,
    fail_object_entry: Option<i32>,
    expected_kind: Option<u32>,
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
    let expected = HOST.with_borrow(|h| h.expected_kind);
    i32::from(
        current
            && index == 0
            && !HOST.with_borrow(|h| h.wrong_leaf)
            && kind as u32 == sys::SCRIPT_TYPE_ARRAY
            && expected.is_none_or(|kind| first as u32 == kind)
            && second == 0,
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

unsafe extern "C" fn set_number(
    _: *mut u8,
    _: *mut c_void,
    _: i32,
    entry: i32,
    kind: u32,
    value: f64,
) -> bool {
    HOST.with_borrow_mut(|h| {
        if h.fail_number_entry == Some(entry) || h.storage.is_none() {
            return false;
        }
        h.numbers.push((entry, kind, value));
        true
    })
}

unsafe extern "C" fn get_number(_: *mut u8, _: *mut c_void, _: i32, entry: i32, _: u32) -> f64 {
    HOST.with_borrow(|h| {
        h.number_reads
            .as_ref()
            .and_then(|values| values.get(entry as usize))
            .copied()
            .unwrap_or(0.0)
    })
}

unsafe extern "C" fn set_bits(
    _: *mut u8,
    _: *mut c_void,
    _: i32,
    entry: i32,
    kind: u32,
    value: u64,
) -> bool {
    HOST.with_borrow_mut(|h| {
        if h.fail_bits_entry == Some(entry) || h.storage.is_none() {
            return false;
        }
        h.bits.push((entry, kind, value));
        true
    })
}

unsafe extern "C" fn get_bits(_: *mut u8, _: *mut c_void, _: i32, entry: i32, _: u32) -> u64 {
    HOST.with_borrow(|h| {
        h.bits_reads.as_ref().and_then(|values| values.get(entry as usize)).copied().unwrap_or(0)
    })
}

unsafe extern "C" fn set_object(
    _: *mut u8,
    _: *mut c_void,
    _: i32,
    entry: i32,
    value: u64,
) -> bool {
    HOST.with_borrow_mut(|h| {
        if h.fail_object_entry == Some(entry) || h.storage.is_none() {
            return false;
        }
        h.objects.push((entry, value));
        true
    })
}

unsafe extern "C" fn get_object(_: *mut u8, _: *mut c_void, _: i32, entry: i32) -> u64 {
    HOST.with_borrow(|h| {
        h.object_reads.as_ref().and_then(|values| values.get(entry as usize)).copied().unwrap_or(0)
    })
}

unsafe extern "C" fn array_length(_: *mut u8, _: *mut c_void, _: i32) -> i32 {
    HOST.with_borrow(|h| {
        h.number_reads
            .as_ref()
            .map(|values| values.len() as i32)
            .or_else(|| h.bits_reads.as_ref().map(|values| values.len() as i32))
            .or_else(|| h.object_reads.as_ref().map(|values| values.len() as i32))
            .unwrap_or(0)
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
    reflection.get_param_array_length = array_length;
    reflection.set_param_array_number = set_number;
    reflection.get_param_array_number = get_number;
    reflection.set_param_array_bits = set_bits;
    reflection.get_param_array_bits = get_bits;
    reflection.set_param_array_object = set_object;
    reflection.get_param_array_object = get_object;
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
    let _cache_guard = reuse::test_cache_guard();
    with_bindings(&BINDS, || {
        for enabled in [false, true] {
            reuse::with_mode(enabled, || {
                HOST.set(Host {
                    generation: 701,
                    expected_kind: Some(sys::SCRIPT_TYPE_STRING),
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
                    // 空批次与有值批次各只调整一次长度，而不是逐项调整。
                    assert_eq!(HOST.with_borrow(|h| h.resizes), 2);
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

#[test]
fn bulk_array_access_resizes_once_and_stops_at_the_first_rejection() {
    let _cache_guard = reuse::test_cache_guard();
    with_bindings(&BINDS, || {
        for enabled in [false, true] {
            reuse::with_mode(enabled, || {
                HOST.set(Host {
                    generation: 901,
                    expected_kind: Some(sys::SCRIPT_TYPE_INT32),
                    ..Host::default()
                });
                let layout = FunctionLayout::resolve_with_directions(
                    "BulkFixture",
                    "Array",
                    &["AB", "C"],
                    &[0, 0],
                )
                .unwrap();
                let mut frame = CallBuffer::new(&layout).unwrap();
                assert!(frame.set_param_array_numbers(0, sys::SCRIPT_TYPE_INT32, &[1.5, 2.5]));
                assert_eq!(HOST.with_borrow(|h| h.resizes), 1);
                assert_eq!(
                    HOST.with_borrow(|h| h.numbers.clone()),
                    vec![(0, sys::SCRIPT_TYPE_INT32, 1.5), (1, sys::SCRIPT_TYPE_INT32, 2.5)]
                );
                at_expect_none(&frame, sys::SCRIPT_TYPE_STRING);

                HOST.with_borrow_mut(|h| h.fail_number_entry = Some(1));
                assert!(!frame.set_param_array_numbers(0, sys::SCRIPT_TYPE_INT32, &[3.0, 4.0]));
                assert_eq!(
                    HOST.with_borrow(|h| h.numbers.clone()),
                    vec![
                        (0, sys::SCRIPT_TYPE_INT32, 1.5),
                        (1, sys::SCRIPT_TYPE_INT32, 2.5),
                        (0, sys::SCRIPT_TYPE_INT32, 3.0),
                    ]
                );

                HOST.with_borrow_mut(|h| {
                    h.fail_number_entry = None;
                    h.number_reads = Some(vec![7.0, 8.0]);
                });
                let mut numbers = [0.0; 4];
                assert_eq!(
                    frame.param_array_numbers_into(0, sys::SCRIPT_TYPE_INT32, &mut numbers),
                    Some(2)
                );
                assert_eq!(numbers, [7.0, 8.0, 0.0, 0.0]);
                let mut too_small = [0.0; 1];
                assert_eq!(
                    frame.param_array_numbers_into(0, sys::SCRIPT_TYPE_INT32, &mut too_small),
                    None
                );

                HOST.with_borrow_mut(|h| {
                    h.expected_kind = Some(sys::SCRIPT_TYPE_OBJECT);
                    h.number_reads = None;
                    h.object_reads = Some(vec![11, 12]);
                });
                assert!(frame.set_param_array_objects(0, sys::SCRIPT_TYPE_OBJECT, &[9, 10]));
                assert_eq!(HOST.with_borrow(|h| h.objects.clone()), vec![(0, 9), (1, 10)]);
                let mut objects = [0; 3];
                assert_eq!(
                    frame.param_array_objects_into(0, sys::SCRIPT_TYPE_OBJECT, &mut objects),
                    Some(2)
                );
                assert_eq!(objects, [11, 12, 0]);

                HOST.with_borrow_mut(|h| {
                    h.expected_kind = Some(sys::SCRIPT_TYPE_INT64);
                    h.object_reads = None;
                    h.bits_reads = Some(vec![15, 16]);
                });
                assert!(frame.set_param_array_bits_bulk(0, sys::SCRIPT_TYPE_INT64, &[13, 14]));
                assert_eq!(
                    HOST.with_borrow(|h| h.bits.clone()),
                    vec![(0, sys::SCRIPT_TYPE_INT64, 13), (1, sys::SCRIPT_TYPE_INT64, 14)]
                );
                let mut bits = [0; 3];
                assert_eq!(
                    frame.param_array_bits_into(0, sys::SCRIPT_TYPE_INT64, &mut bits),
                    Some(2)
                );
                assert_eq!(bits, [15, 16, 0]);
            });
        }
    });
}

fn at_expect_none(frame: &CallBuffer, kind: u32) {
    let mut values = [0.0; 1];
    assert_eq!(frame.param_array_numbers_into(0, kind, &mut values), None);
}

#[test]
fn bulk_array_empty_kind_and_first_rejection_boundaries_hold() {
    let _cache_guard = reuse::test_cache_guard();
    with_bindings(&BINDS, || {
        for enabled in [false, true] {
            reuse::with_mode(enabled, || {
                HOST.set(Host {
                    generation: 1101,
                    expected_kind: Some(sys::SCRIPT_TYPE_INT32),
                    ..Host::default()
                });
                let layout = FunctionLayout::resolve_with_directions(
                    "BulkEdgeFixture",
                    "Array",
                    &["AB", "C"],
                    &[0, 0],
                )
                .unwrap();
                let mut frame = CallBuffer::new(&layout).unwrap();

                // 空批次仍核对槽位并只调整一次长度。
                let resizes = HOST.with_borrow(|h| h.resizes);
                assert!(frame.set_param_array_numbers(0, sys::SCRIPT_TYPE_INT32, &[]));
                assert_eq!(HOST.with_borrow(|h| h.resizes), resizes + 1);
                assert!(HOST.with_borrow(|h| h.numbers.is_empty()));

                // 元素种类不符必须在调整长度前拒绝。
                assert!(!frame.set_param_array_numbers(0, sys::SCRIPT_TYPE_FLOAT, &[1.0]));
                assert_eq!(HOST.with_borrow(|h| h.resizes), resizes + 1);

                // 空数组读取不访问元素，输出缓冲原样保留；错误 kind 同样不写入。
                HOST.with_borrow_mut(|h| h.number_reads = Some(Vec::new()));
                let mut untouched_numbers = [7.0; 2];
                assert_eq!(
                    frame.param_array_numbers_into(
                        0,
                        sys::SCRIPT_TYPE_INT32,
                        &mut untouched_numbers,
                    ),
                    Some(0)
                );
                assert_eq!(untouched_numbers, [7.0; 2]);
                assert_eq!(
                    frame.param_array_numbers_into(
                        0,
                        sys::SCRIPT_TYPE_FLOAT,
                        &mut untouched_numbers,
                    ),
                    None
                );
                assert_eq!(untouched_numbers, [7.0; 2]);

                // 整数位载荷：首个拒绝后停止，空输入同样只调整一次长度。
                HOST.with_borrow_mut(|h| {
                    h.expected_kind = Some(sys::SCRIPT_TYPE_INT64);
                    h.number_reads = None;
                });
                let resizes = HOST.with_borrow(|h| h.resizes);
                assert!(frame.set_param_array_bits_bulk(0, sys::SCRIPT_TYPE_INT64, &[]));
                assert_eq!(HOST.with_borrow(|h| h.resizes), resizes + 1);
                assert!(HOST.with_borrow(|h| h.bits.is_empty()));
                assert!(frame.set_param_array_bits_bulk(0, sys::SCRIPT_TYPE_INT64, &[1, 2]));
                HOST.with_borrow_mut(|h| h.fail_bits_entry = Some(1));
                assert!(!frame.set_param_array_bits_bulk(0, sys::SCRIPT_TYPE_INT64, &[3, 4]));
                assert_eq!(
                    HOST.with_borrow(|h| h.bits.clone()),
                    vec![
                        (0, sys::SCRIPT_TYPE_INT64, 1),
                        (1, sys::SCRIPT_TYPE_INT64, 2),
                        (0, sys::SCRIPT_TYPE_INT64, 3),
                    ]
                );
                HOST.with_borrow_mut(|h| {
                    h.fail_bits_entry = None;
                    h.bits_reads = Some(Vec::new());
                });
                let mut untouched_bits = [9u64; 2];
                assert_eq!(
                    frame.param_array_bits_into(0, sys::SCRIPT_TYPE_INT64, &mut untouched_bits),
                    Some(0)
                );
                assert_eq!(untouched_bits, [9; 2]);
                assert_eq!(
                    frame.param_array_bits_into(0, sys::SCRIPT_TYPE_FLOAT, &mut untouched_bits),
                    None
                );
                assert_eq!(untouched_bits, [9; 2]);
                HOST.with_borrow_mut(|h| h.bits_reads = Some(vec![5, 6]));
                let mut too_small_bits = [0u64; 1];
                assert_eq!(
                    frame.param_array_bits_into(0, sys::SCRIPT_TYPE_INT64, &mut too_small_bits),
                    None
                );
                assert_eq!(too_small_bits, [0]);

                // 对象 ID 走同一批量边界：空输入、首个拒绝、错误 kind 与过小输出。
                HOST.with_borrow_mut(|h| {
                    h.expected_kind = Some(sys::SCRIPT_TYPE_OBJECT);
                    h.bits_reads = None;
                });
                let resizes = HOST.with_borrow(|h| h.resizes);
                assert!(frame.set_param_array_objects(0, sys::SCRIPT_TYPE_OBJECT, &[]));
                assert_eq!(HOST.with_borrow(|h| h.resizes), resizes + 1);
                assert!(HOST.with_borrow(|h| h.objects.is_empty()));
                assert!(frame.set_param_array_objects(0, sys::SCRIPT_TYPE_OBJECT, &[5, 6]));
                HOST.with_borrow_mut(|h| h.fail_object_entry = Some(1));
                assert!(!frame.set_param_array_objects(0, sys::SCRIPT_TYPE_OBJECT, &[7, 8]));
                assert_eq!(HOST.with_borrow(|h| h.objects.clone()), vec![(0, 5), (1, 6), (0, 7)]);
                HOST.with_borrow_mut(|h| {
                    h.fail_object_entry = None;
                    h.object_reads = Some(Vec::new());
                });
                let mut untouched_objects = [9u64; 2];
                assert_eq!(
                    frame.param_array_objects_into(
                        0,
                        sys::SCRIPT_TYPE_OBJECT,
                        &mut untouched_objects,
                    ),
                    Some(0)
                );
                assert_eq!(untouched_objects, [9; 2]);
                assert_eq!(
                    frame.param_array_objects_into(
                        0,
                        sys::SCRIPT_TYPE_INT32,
                        &mut untouched_objects,
                    ),
                    None
                );
                assert_eq!(untouched_objects, [9; 2]);
                HOST.with_borrow_mut(|h| h.object_reads = Some(vec![11, 12]));
                let mut too_small_objects = [0u64; 1];
                assert_eq!(
                    frame.param_array_objects_into(
                        0,
                        sys::SCRIPT_TYPE_OBJECT,
                        &mut too_small_objects,
                    ),
                    None
                );
                assert_eq!(too_small_objects, [0]);

                // 帧失效后所有批量入口都必须拒绝，且不再触碰宿主元素。
                let written =
                    HOST.with_borrow(|h| (h.numbers.len(), h.bits.len(), h.objects.len()));
                HOST.with_borrow_mut(|h| h.storage = None);
                assert!(!frame.set_param_array_numbers(0, sys::SCRIPT_TYPE_INT32, &[1.0]));
                assert!(!frame.set_param_array_bits_bulk(0, sys::SCRIPT_TYPE_INT64, &[]));
                assert!(!frame.set_param_array_objects(0, sys::SCRIPT_TYPE_OBJECT, &[]));
                assert_eq!(
                    frame.param_array_numbers_into(0, sys::SCRIPT_TYPE_INT32, &mut []),
                    None
                );
                assert_eq!(frame.param_array_bits_into(0, sys::SCRIPT_TYPE_INT64, &mut []), None);
                assert_eq!(
                    frame.param_array_objects_into(0, sys::SCRIPT_TYPE_OBJECT, &mut []),
                    None
                );
                assert_eq!(
                    HOST.with_borrow(|h| (h.numbers.len(), h.bits.len(), h.objects.len())),
                    written
                );
            });
        }
    });
}

fn cache_layout(
    generation: u64,
    class_name: &'static str,
    function_name: &'static str,
) -> FunctionLayout {
    FunctionLayout {
        class: ptr::dangling_mut::<c_void>(),
        function: ptr::dangling_mut::<c_void>(),
        generation,
        shape: FrameShape {
            size: 8,
            alignment: 8,
            return_offset: -1,
        },
        offsets: [-1; MAX_PARAMS],
        class_name,
        function_name,
    }
}

#[test]
fn layout_cache_indices_stay_inside_the_fixed_slots() {
    static BINDING: LazyLock<ReflectionBinds> = LazyLock::new(ReflectionBinds::unused_for_test);
    let reflection: &'static ReflectionBinds = &BINDING;
    // 容量固定为数组长度；任意哈希结果都必须落在一个现有槽位上。
    for index in 0..reuse::MAX_LAYOUTS * 4 {
        let name = format!("N{index}");
        let names = [name.as_str()];
        let directions = [0u8];
        let query =
            reuse::Query::new(reflection, 55_001, ("SlotBound", "Array"), &names, &directions);
        assert!(query.slot() < reuse::MAX_LAYOUTS);
    }
}

#[test]
fn rejected_layout_inserts_keep_the_previous_entry_and_no_partial_state() {
    let _cache_guard = reuse::test_cache_guard();
    static BINDING: LazyLock<ReflectionBinds> = LazyLock::new(ReflectionBinds::unused_for_test);
    const GENERATION: u64 = 54_001;
    const CLASS: &str = "RejectedInsert";
    const FUNCTION: &str = "Array";
    let reflection: &'static ReflectionBinds = &BINDING;
    let names = ["AB", "C"];
    let directions = [0u8, 0];
    let query = reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), &names, &directions);
    query.insert(cache_layout(GENERATION, CLASS, FUNCTION));
    assert!(query.lookup().is_some());

    // 同槽位的错误目标或世代只能被拒绝，不能覆盖仍有效的完整同源条目。
    for layout in [
        cache_layout(GENERATION, "Other", FUNCTION),
        cache_layout(GENERATION, CLASS, "Other"),
        cache_layout(GENERATION + 1, CLASS, FUNCTION),
    ] {
        query.insert(layout);
        assert_eq!(query.lookup().map(|layout| layout.generation), Some(GENERATION));
    }

    // 第二个名称超出剩余字节上限：已复制的第一个名称不得留下半条目。
    let oversized = "x".repeat(reuse::MAX_NAME_BYTES);
    let split = ["AB", oversized.as_str()];
    let failed = reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), &split, &[]);
    failed.insert(cache_layout(GENERATION, CLASS, FUNCTION));
    assert!(failed.lookup().is_none());
    assert!(query.lookup().is_some());
}

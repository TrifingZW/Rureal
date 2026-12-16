//! Run both policies without mutating the environment or the process host.

use super::*;
use std::cell::Cell;
use std::ffi::CStr;
use std::sync::LazyLock;

#[test]
fn stats_snapshots_are_per_field_and_never_reset() {
    let earlier = FrameReuseStats {
        layout_hits: 4,
        layout_misses: 9,
    };
    let later = FrameReuseStats {
        layout_hits: 7,
        layout_misses: 9,
    };
    assert_eq!(
        later.saturating_since(earlier),
        FrameReuseStats {
            layout_hits: 3,
            layout_misses: 0,
        }
    );
    // A caller that reverses the snapshots gets saturation, not a wrapped large value.
    assert_eq!(earlier.saturating_since(later).layout_hits, 0);
}

// 每个测试独占一个绑定身份，避免并行测试共用同一缓存世代。
static CACHE_IDENTITY: LazyLock<ReflectionBinds> = LazyLock::new(ReflectionBinds::unused_for_test);
static CACHE_OTHER_BINDING: LazyLock<ReflectionBinds> =
    LazyLock::new(ReflectionBinds::unused_for_test);
static CACHE_LIMITS: LazyLock<ReflectionBinds> = LazyLock::new(ReflectionBinds::unused_for_test);
static CACHE_COLLISION: LazyLock<ReflectionBinds> = LazyLock::new(ReflectionBinds::unused_for_test);

/// 只用于缓存键校验，不经过宿主，也不会被任何宿主调用使用。
fn test_layout(
    generation: u64,
    class_name: &'static str,
    function_name: &'static str,
) -> FunctionLayout {
    FunctionLayout {
        class: ptr::dangling_mut::<core::ffi::c_void>(),
        function: ptr::dangling_mut::<core::ffi::c_void>(),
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
fn layout_cache_requires_full_signature_binding_and_generation() {
    let _cache_guard = reuse::test_cache_guard();
    const GENERATION: u64 = 51_001;
    const CLASS: &str = "CacheFixture";
    const FUNCTION: &str = "Array";
    let reflection: &'static ReflectionBinds = &CACHE_IDENTITY;
    let names = ["AB", "C"];
    let directions = [0, 0];
    let query = reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), &names, &directions);
    query.insert(test_layout(GENERATION, CLASS, FUNCTION));
    assert!(query.lookup().is_some());

    let mutations: [(&[&str], &[u8]); 4] = [
        (&["C", "AB"], &[0, 0]),
        (&["A", "BC"], &[0, 0]),
        (&["AB", "C"], &[0, 1]),
        (&["AB"], &[0]),
    ];
    for (names, directions) in mutations {
        let wrong = reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), names, directions);
        assert!(wrong.lookup().is_none(), "参数序列或方向不同不得命中");
    }
    for (class, function) in [("CacheFixtureOther", FUNCTION), (CLASS, "Other")] {
        let wrong =
            reuse::Query::new(reflection, GENERATION, (class, function), &names, &directions);
        assert!(wrong.lookup().is_none(), "类或函数身份不同不得命中");
    }
    let newer =
        reuse::Query::new(reflection, GENERATION + 1, (CLASS, FUNCTION), &names, &directions);
    assert!(newer.lookup().is_none(), "世代变化必须失效旧计划");
    let other_binding =
        reuse::Query::new(&CACHE_OTHER_BINDING, GENERATION, (CLASS, FUNCTION), &names, &directions);
    assert!(other_binding.lookup().is_none(), "反射绑定身份不同不得复用");
}

#[test]
fn layout_cache_upper_bounds_are_rejections_not_partial_entries() {
    let _cache_guard = reuse::test_cache_guard();
    use reuse::MAX_NAME_BYTES;
    const GENERATION: u64 = 52_001;
    const CLASS: &str = "CacheLimits";
    const FUNCTION: &str = "Array";
    let reflection: &'static ReflectionBinds = &CACHE_LIMITS;
    let layout = test_layout(GENERATION, CLASS, FUNCTION);

    let boundary = vec!["abcdefgh"; MAX_PARAMS];
    let query = reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), &boundary, &[]);
    query.insert(layout);
    assert!(query.lookup().is_some(), "恰好等于参数与字节上限的键必须可缓存");

    let too_many = vec!["a"; MAX_PARAMS + 1];
    let query = reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), &too_many, &[]);
    query.insert(layout);
    assert!(query.lookup().is_none(), "参数数量超过上限不得缓存");

    let oversized = "a".repeat(MAX_NAME_BYTES + 1);
    let names = [oversized.as_str()];
    let query = reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), &names, &[]);
    query.insert(layout);
    assert!(query.lookup().is_none(), "名称字节超过上限不得缓存");

    let directions = vec![0u8; MAX_PARAMS + 1];
    let names = ["AB", "C"];
    let query = reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), &names, &directions);
    query.insert(layout);
    assert!(query.lookup().is_none(), "方向序列超过上限不得缓存");
}

#[test]
fn colliding_slots_evict_but_never_serve_the_wrong_signature() {
    let _cache_guard = reuse::test_cache_guard();
    const GENERATION: u64 = 53_001;
    const CLASS: &str = "CacheCollision";
    const FUNCTION: &str = "Array";
    let reflection: &'static ReflectionBinds = &CACHE_COLLISION;
    let layout = test_layout(GENERATION, CLASS, FUNCTION);
    let names = ["AB", "C"];
    let directions = [0, 0];
    let stored = reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), &names, &directions);
    stored.insert(layout);
    assert!(stored.lookup().is_some());

    let candidate = (0..10_000u32)
        .map(|index| format!("C{index}"))
        .find(|candidate| {
            let probe = [candidate.as_str(), "C"];
            reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), &probe, &directions).slot()
                == stored.slot()
        })
        .expect("应能找到同槽位的不同签名");
    let other_names = [candidate.as_str(), "C"];
    let other =
        reuse::Query::new(reflection, GENERATION, (CLASS, FUNCTION), &other_names, &directions);
    assert_eq!(other.slot(), stored.slot());
    // 槽位相同也必须按完整签名拒绝，不能把旧计划借给不同参数序列。
    assert!(other.lookup().is_none());
    other.insert(layout);
    assert!(stored.lookup().is_none(), "冲突键只驱逐旧条目");
    assert!(other.lookup().is_some(), "冲突键必须能取回自己的条目");
}

#[test]
fn stats_are_optional_when_disabled_and_reading_never_resets() {
    let _cache_guard = reuse::test_cache_guard();
    reuse::with_mode(false, || {
        assert_eq!(frame_reuse_stats(), None);
    });
    reuse::with_mode(true, || {
        let first = frame_reuse_stats().expect("启用后必须可读");
        let second = frame_reuse_stats().expect("重复读取不得清空");
        assert!(second.layout_hits >= first.layout_hits);
        assert!(second.layout_misses >= first.layout_misses);
    });
}

#[test]
fn legacy_layout_cache_is_bounded_and_generation_scoped() {
    const IDENTITY: usize = 0x5eed;
    let key =
        |index: usize| (format!("Class{index}"), "Function".to_owned(), Vec::new(), Vec::new());
    let mut cache = std::collections::BTreeMap::new();
    for index in 0..MAX_LEGACY_LAYOUTS {
        let layout = test_layout(7, "<class>", "<function>");
        legacy_cache_put(&mut cache, IDENTITY, key(index), layout);
    }
    assert_eq!(cache.len(), MAX_LEGACY_LAYOUTS);
    assert!(legacy_cache_get(&cache, IDENTITY, 7, &key(0)).is_some());

    // 固定容量满后新键触发整体清空，绝不无界增长。
    legacy_cache_put(
        &mut cache,
        IDENTITY,
        key(MAX_LEGACY_LAYOUTS),
        test_layout(7, "<class>", "<function>"),
    );
    assert_eq!(cache.len(), 1);
    assert!(legacy_cache_get(&cache, IDENTITY, 7, &key(0)).is_none());
    assert!(legacy_cache_get(&cache, IDENTITY, 7, &key(MAX_LEGACY_LAYOUTS)).is_some());

    // 世代或绑定身份变化后旧计划不得命中；条目本身仍可在容量内保留。
    assert!(legacy_cache_get(&cache, IDENTITY, 8, &key(MAX_LEGACY_LAYOUTS)).is_none());
    assert!(legacy_cache_get(&cache, IDENTITY + 1, 7, &key(MAX_LEGACY_LAYOUTS)).is_none());

    // 另一身份写入不会误删仍在容量内的旧身份条目，但旧条目只在原身份/世代下命中。
    legacy_cache_put(&mut cache, IDENTITY + 1, key(1), test_layout(8, "<class>", "<function>"));
    assert_eq!(cache.len(), 2);
    assert!(legacy_cache_get(&cache, IDENTITY, 7, &key(MAX_LEGACY_LAYOUTS)).is_some());
    assert!(legacy_cache_get(&cache, IDENTITY + 1, 8, &key(1)).is_some());
}

#[test]
fn empty_strings_never_allocate_on_either_marshaling_path() {
    for enabled in [false, true] {
        reuse::with_mode(enabled, || {
            let before = marshal::stats();
            let encoded = marshal::with_utf8("", |value| value.to_bytes().is_empty());
            assert_eq!(encoded, Some(true));
            let after = marshal::stats();
            assert_eq!(after.allocations - before.allocations, 0);
            assert_eq!(after.bytes_copied - before.bytes_copied, 0);

            let calls = Cell::new(0);
            let before = marshal::stats();
            let value = marshal::read_utf8(
                || true,
                |_, _| {
                    calls.set(calls.get() + 1);
                    0
                },
            );
            assert_eq!(value.as_deref(), Some(""));
            assert_eq!(calls.get(), 1);
            let after = marshal::stats();
            assert_eq!(after.allocations - before.allocations, 0);
            assert_eq!(after.bytes_copied - before.bytes_copied, 0);
        });
    }
}

#[test]
fn scratch_is_call_local_and_rejects_nul_on_both_storage_paths() {
    for enabled in [false, true] {
        reuse::with_mode(enabled, || {
            let long = "长".repeat(512);
            for text in ["", "β", &long] {
                marshal::with_utf8(text, |outer| {
                    marshal::with_utf8("nested", |inner| {
                        assert_eq!(inner, c"nested");
                        assert_eq!(outer.to_bytes(), text.as_bytes());
                    })
                    .unwrap();
                })
                .unwrap();
                let names = [text, "guard"];
                marshal::with_names(&names, |raw| {
                    for (index, expected) in names.iter().enumerate() {
                        // SAFETY: Both strings are in the callback's live pointer table.
                        let name = unsafe { CStr::from_ptr(*raw.add(index)) };
                        assert_eq!(name.to_bytes(), expected.as_bytes());
                    }
                })
                .unwrap();
                let bad = format!("{text}\0tail");
                assert!(marshal::with_utf8(&bad, |_| panic!("invalid input")).is_none());
                assert!(marshal::with_names(&[&bad], |_| panic!("invalid names")).is_none());
            }
            assert!(marshal::with_names(&[""; MAX_PARAMS + 1], |_| ()).is_none());
        });
    }
}

#[test]
fn owned_strings_copy_short_values_once_and_recheck_liveness_on_retry() {
    for enabled in [false, true] {
        reuse::with_mode(enabled, || {
            for text in ["", "引擎", &"x".repeat(63), &"x".repeat(64), &"β".repeat(1024)] {
                let calls = Cell::new(0);
                let value = marshal::read_utf8(
                    || true,
                    |out, capacity| {
                        calls.set(calls.get() + 1);
                        let len = text.len();
                        if capacity as usize > len {
                            // SAFETY: The reader owns capacity bytes, including the trailing NUL.
                            unsafe {
                                ptr::copy_nonoverlapping(text.as_ptr(), out.cast(), len);
                                out.add(len).write(0);
                            }
                        }
                        len as i32
                    },
                );
                assert_eq!(value.as_deref(), Some(text));
                let expected_calls = if text.is_empty() || (enabled && text.len() < 64) {
                    1
                } else {
                    2
                };
                assert_eq!(calls.get(), expected_calls);
            }
            let calls = Cell::new(0);
            let retired = marshal::read_utf8(
                || calls.get() == 0,
                |_, _| {
                    calls.set(calls.get() + 1);
                    100
                },
            );
            assert!(retired.is_none());
            assert_eq!(calls.get(), 1);
            for size in [-1, i32::MAX] {
                assert!(marshal::read_utf8(|| true, |_, _| size).is_none());
            }
            if enabled {
                // 探测读取后返回值等于容量代表缓冲区不足。
                assert!(marshal::read_utf8(|| true, |_, cap| cap).is_none());
            } else {
                // 未启用局部暂存时首次读取容量为 0，返回值 0 只可能表示空串。
                assert_eq!(marshal::read_utf8(|| true, |_, cap| cap).as_deref(), Some(""));
            }
            let still_live = Cell::new(true);
            let copied = marshal::read_utf8(
                || still_live.get(),
                |_, _| {
                    still_live.set(false);
                    0
                },
            );
            assert!(copied.is_none(), "retired during an empty read");
            assert!(
                marshal::read_utf8(
                    || true,
                    |out, cap| {
                        if cap > 1 {
                            // SAFETY: The output has room for one malformed byte and a NUL.
                            unsafe { out.cast::<u8>().write(0xff) };
                        }
                        1
                    },
                )
                .is_none()
            );
        });
    }
}

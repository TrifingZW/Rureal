//! Run both policies without mutating the environment or the process host.

use super::*;
use std::cell::Cell;
use std::ffi::CStr;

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
                assert_eq!(
                    calls.get(),
                    if enabled && text.len() < 64 {
                        1
                    } else {
                        2
                    }
                );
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
            assert!(marshal::read_utf8(|| true, |_, cap| cap).is_none());
            let still_live = Cell::new(true);
            let copied = marshal::read_utf8(
                || still_live.get(),
                |out, _| {
                    if !out.is_null() {
                        still_live.set(false);
                    }
                    0
                },
            );
            assert!(copied.is_none(), "retired while copying even an empty string");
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

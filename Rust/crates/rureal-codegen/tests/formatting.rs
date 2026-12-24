//! 进程内确定性格式化的源码约束与重复生成检查。

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[test]
fn codegen_sources_do_not_spawn_an_external_formatter() {
    let process_command = concat!("Command::new(", "\"rustfmt\"", ")");
    let process_import = concat!("std::process::", "Command");
    for source in [include_str!("../src/workspace.rs"), include_str!("../src/format.rs")] {
        assert!(!source.contains(process_command));
        assert!(!source.contains(process_import));
    }
}

#[test]
fn repeated_generation_formats_identically_without_external_process() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("rureal-codegen-formatting")
        .join(format!("format-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir_all(&directory).expect("create scratch directory");
    let scratch = Scratch(directory);
    let shard = common::snapshot(vec![common::class(
        "UFormattingFixture",
        "/Script/Fixture.FormattingFixture",
        vec![
            common::property("Health", common::scalar("Double")),
            common::property("Label", common::string("FString")),
        ],
        Vec::new(),
    )]);
    fs::write(scratch.0.join("Fixture.rureal.json"), shard.to_string()).expect("write shard");
    common::write_manifest(&scratch.0);
    let output = scratch.0.join("generated");

    let (first, first_report) =
        common::generate_split_tree_with_report(&scratch.0, &output).expect("first generation");
    assert!(first_report.changed);
    for (path, source) in &first.files {
        assert!(source.ends_with('\n'), "{path} must end with newline");
        assert!(!source.contains('\r'), "{path} must use LF line endings");
        assert!(
            source.lines().all(|line| !line.ends_with([' ', '\t'])),
            "{path} must not have trailing whitespace"
        );
    }

    let (second, second_report) =
        common::generate_split_tree_with_report(&scratch.0, &output).expect("second generation");
    assert!(!second_report.changed);
    assert_eq!(first.files, second.files);
}

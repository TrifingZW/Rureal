"""Collect M6-01 codegen, Cargo and archive costs. Python 3.10+, stdlib only.

Explicit opt-in, no editor, stage, UBT, Cook or packaging invocation. Read
MeasureBenchmark.zh-CN.md for scope and prerequisites before collecting data.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import stat
import subprocess
import sys
import time
from uuid import uuid4

if __package__:
    from . import RurealBenchmarkBudget as budget
else:
    import RurealBenchmarkBudget as budget


WORKSPACE = Path(__file__).resolve().parents[2] / "Rust"
HEADER = budget.BENCHMARK
RECEIPT = budget.COST_TABLE


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def sha(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def save_json(path: Path, data: dict) -> str:
    path.write_bytes((json.dumps(data, sort_keys=True, indent=2, ensure_ascii=False) + "\n").encode())
    return sha(path)


def engine_bindings(root: Path) -> list[Path]:
    """Locate Cargo build-script output for build/<pkg>-<hash>/out or build/<pkg>/<hash>/out."""
    return sorted(path for path in (root / "compile").rglob("generated.rs")
                  if path.parent.name == "out"
                  and any(part == "rureal-engine" or part.startswith("rureal-engine-")
                          for part in path.relative_to(root).parts))


def read_identity(benchmark: Path, project: Path) -> tuple[str, dict[str, str]]:
    """Check the wire format without turning the budget's coverage gate into a capture prerequisite."""
    rows = budget.rows(budget.read(benchmark).decode("utf-8"), HEADER, "benchmark")
    identity = rows[0]["identity"]
    plan = budget.parse_plan(budget.suite2_plan(identity))
    pending = {(*case, phase) for case in plan.cases for phase in ("cold", "hot")}
    for row in rows:
        key = row["workload"], row["implementation"], row["phase"]
        require(row["identity"] == identity, "Mixed benchmark identities")
        require(key in pending, f"Duplicate or unexpected benchmark key: {key}")
        pending.remove(key)
        if row["status"] == "NotRun":
            budget.label(row["reason"], "NotRun reason")
            require(not any(row[name] for name in HEADER[4:10]), f"NotRun contains measurements: {key}")
            continue
        budget.measured(row)
        _, samples, iterations = plan.cases[key[:2]]
        shape = (samples, iterations) if key[2] == "hot" else (1, 1)
        require((row["samples"], row["iterations"]) == tuple(map(str, shape)), f"Wrong sample shape: {key}")
        p50 = budget.number(row["p50_ns"], "p50_ns")
        p95 = budget.number(row["p95_ns"], "p95_ns")
        require(p50 <= p95 and (key[2] == "hot" or p50 == p95), f"Invalid percentiles: {key}")
        for name in ("allocs_per_call", "bytes_copied_per_call"):
            if row[name]:
                budget.number(row[name], name, allow_zero=True)
    require(not pending, f"Missing benchmark keys: {sorted(pending)}")
    fields = dict(pair.split("=", 1) for pair in identity.split(";"))
    require(sys.platform == "win32" and platform.machine().casefold() in {"amd64", "x86_64"}
            and fields["suite"] == "2" and fields["ue"].startswith("5.8.")
            and fields["machine"].casefold() == os.environ.get("COMPUTERNAME", "").casefold()
            and fields["platform"] == "Win64" and fields["arch"] == "x86_64"
            and fields["configuration"] == "Development" and fields["target"] == "Editor"
            and fields["rust"] == "ARurealBenchmarkActor" and fields["project"] == project.stem,
            "Requires this machine's UE 5.8 Win64 x86_64 Development Editor dedicated fixture capture")
    require(any(row["workload"] == "i32_identity" and row["implementation"] == "Rust"
                and row["phase"] == "hot" and row["status"] == "Measured" for row in rows),
            "No measured dedicated Rust identity dispatch")
    return identity, fields


def copy_corpus(project: Path, reflection: Path, destination: Path) -> dict:
    """Give xtask generate and build.rs identical, explicitly selected UHT input."""
    manifest = project.parent / "Binaries/Rust/Win64/rureal_benchmark.Development.Editor.RurealLoad.json"
    data = json.loads(manifest.read_bytes())
    target = data["identity"]
    expected = dict(platform="Win64", arch="x86_64", configuration="Development", targetType="Editor",
                    targetName=project.stem + "Editor", module="rureal_benchmark", profile="debug",
                    targetTriple="x86_64-pc-windows-msvc")
    require(manifest.stat().st_mtime_ns <= (project.parent / "Saved/Rureal/Benchmark.tsv").stat().st_mtime_ns,
            "Benchmark predates the staged Editor manifest")
    require(data["schemaVersion"] == 2 and data["name"] == expected["module"]
            and all(target[key] == value for key, value in expected.items()), "Wrong staged Editor target")
    require(bool(re.fullmatch(r"rureal_benchmark(?:-[a-f0-9]{16})?\.dll", data["library"]))
            and "sha256:" + sha(manifest.parent / data["library"]) == data["libraryHash"],
            "Editor DLL does not match the deployment manifest")
    destination.mkdir(parents=True)
    for source in reflection.glob("*.rureal.json"):
        require(source.is_file() and not source.is_symlink(), f"Unexpected shard: {source}")
        shutil.copyfile(source, destination / source.name)
    shards = [{"name": path.name, "hash": "sha256:" + sha(path)}
              for path in sorted(destination.iterdir(), key=lambda path: path.name)]
    aggregate = "".join(f"{item['name']}\0{item['hash']}\n" for item in shards).encode()
    schema_hash = "sha256:" + hashlib.sha256(aggregate).hexdigest()
    require(bool(shards) and shards == data["schema"]["shards"]
            and schema_hash == data["schema"]["hash"] == target["schemaHash"],
            "UHT shard set or digest differs from the deployed benchmark module")
    return {"manifest_sha256": sha(manifest), "library": data["library"], "libraryHash": data["libraryHash"],
            "target": target, "shards": shards}


def archive_bytes(report: Path, project: Path, fields: dict[str, str], evidence: dict) -> int:
    """Measure the companion Development Game archive, not the Editor DLL or just its paks."""
    data = json.loads(report.read_bytes())
    require(data["cookPackage"] == "Passed" and data["uatExitCode"] == 0 and data["targetType"] == "Game"
            and data["configuration"] == fields["configuration"] and data["platform"] == fields["platform"]
            and Path(data["project"]).samefile(project) and data["target"] == project.stem,
            "Cook report does not identify the matching successful Game package")
    version = data["engineVersion"]
    engine = ".".join(str(version[key]) for key in ("MajorVersion", "MinorVersion", "PatchVersion"))
    require(fields["ue"].split("-", 1)[0].split("+", 1)[0] == engine, "Editor and Game UE versions differ")
    root = Path(data["archiveDirectory"])
    require(root.is_absolute() and root.parent == report.parent / "archive" and root.is_dir(),
            "Expected a single target archive beside the Cook report")
    for path in (root.parent, root):
        require(not path.lstat().st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT,
                f"Linked archive directory: {path}")
    inventory = {}
    seen = set()
    for folder, children, files in os.walk(root, onerror=raise_io):
        for name in [*children, *files]:
            path = Path(folder) / name
            require(not path.lstat().st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT, f"Reparse point: {path}")
        for name in files:
            path = Path(folder) / name
            info = path.stat()
            file_id = info.st_dev, info.st_ino
            require(stat.S_ISREG(info.st_mode) and info.st_ino and file_id not in seen,
                    f"Non-regular, unidentifiable or duplicate archive file: {path}")
            seen.add(file_id)
            inventory[path.relative_to(root).as_posix()] = {"bytes": info.st_size, "sha256": sha(path)}
    for key in ("executable", "manifest", "library"):
        relative = (report.parent / data[key]).resolve(strict=True).relative_to(root).as_posix()
        item = inventory[relative]
        require(item["bytes"] > 0 and item["sha256"] == data[key + "Sha256"], f"Changed archived {key}")
    deployed = json.loads((report.parent / data["manifest"]).read_bytes())
    target = deployed["identity"]
    require(target == data["manifestIdentity"] and target["targetName"] == project.stem
            and target["targetType"] == "Game" and target["platform"] == fields["platform"]
            and target["arch"] == fields["arch"] and target["configuration"] == fields["configuration"]
            and deployed["libraryHash"] == "sha256:" + data["librarySha256"]
            and Path(data["library"]).name == deployed["library"], "Game deployment mismatch")
    expected = data["pakInventory"] + data["ioStoreInventory"]
    observed = {key: item["sha256"] for key, item in inventory.items()
                if key.startswith(project.stem + "/Content/Paks/") and key.lower().endswith((".pak", ".utoc", ".ucas"))}
    require(bool(data["pakInventory"]) and len(expected) == len(observed)
            and {item["path"]: item["sha256"] for item in expected} == observed, "Archive inventory mismatch")
    evidence["game"] = {"report_sha256": sha(report), "target": target, "files": inventory}
    total = sum(item["bytes"] for item in inventory.values())
    return budget.count(str(total), "package_bytes", 2**63 - 1)


def raise_io(error: OSError) -> None:
    raise error


def collect(args: argparse.Namespace) -> int:
    captured_utc = budget.utc_now()
    run_id = uuid4().hex
    project = args.project.resolve(strict=True)
    require(project.suffix == ".uproject" and project.is_file(), "Expected an existing .uproject")
    require((project.parent / "Plugins/Rureal/Rust").samefile(WORKSPACE), "Use the project's own plugin sources")
    require(bool(re.fullmatch(r"[a-f0-9]{40}(?:[a-f0-9]{24})?", args.source_revision))
            and int(args.source_revision, 16) != 0, "Expected a full lowercase source revision")
    out = args.output.resolve()
    require(not out.is_relative_to(project.parent) and not out.is_relative_to(WORKSPACE.parent),
            "Use a new evidence directory outside the project and plugin")
    require(bool(args.incremental_edit) == bool(args.incremental_append),
            "Provide both --incremental-edit and --incremental-append, or neither")
    if args.cook_report:
        require(not out.is_relative_to(args.cook_report.resolve().parent), "Do not modify Cook evidence")
    out.mkdir(parents=True, exist_ok=False)
    benchmark = project.parent / "Saved/Rureal/Benchmark.tsv"
    copy = out / "Benchmark.tsv"
    raw = budget.read(benchmark)
    copy.write_bytes(raw)
    identity, fields = read_identity(copy, project)
    receipt = dict(identity=identity, run_id=run_id, captured_utc=captured_utc, source_revision=args.source_revision,
                   benchmark_sha256=budget.digest(raw), status="NotRun", reason="incomplete cost capture")
    evidence = {"steps": {}, "uht": "NotRun: using deployed snapshot, not timing UHT",
                "counters": "No additional instrumentation; retain the original Benchmark.tsv fields"}
    env = os.environ.copy()
    env["CARGO_NET_OFFLINE"] = "true"

    def invoke(label: str, *command: str) -> tuple[str, str]:
        # Keep Cargo's JSON intact. The timer includes rtk proxy + child launch and output capture.
        argv = ["rtk", "proxy", *command]
        start = time.perf_counter_ns()
        proc = subprocess.run(argv, cwd=WORKSPACE, env=env, timeout=1800,
                              stdin=subprocess.DEVNULL, capture_output=True, check=False)
        end = time.perf_counter_ns()
        elapsed = end - start
        duration = f"{elapsed // 1_000_000}.{elapsed % 1_000_000:06d}"
        step = {"command": argv, "exit": proc.returncode, "start_ns": start, "end_ns": end, "ms": duration}
        evidence["steps"][label] = step
        for suffix, content in (("out", proc.stdout), ("err", proc.stderr)):
            log = out / f"{label}.{suffix}"
            log.write_bytes(content)
            step[suffix] = sha(log)
        require(elapsed > 0 and proc.returncode == 0, f"{label} failed; inspect its logs")
        return proc.stdout.decode("utf-8"), duration

    def build(label: str, package: str, *options: str) -> tuple[dict, str]:
        text, elapsed = invoke(label, "cargo", "build", "--locked", "--offline", "-p", package,
                               "--message-format=json", *options)
        messages = [json.loads(line) for line in text.splitlines()]
        artifacts = [message for message in messages if message["reason"] == "compiler-artifact"
                     and message["target"]["name"] == package.replace("-", "_")]
        # A crate that exposes both lib and bin targets reports two artifacts; time the executable.
        artifacts = [artifact for artifact in artifacts if "bin" in artifact["target"]["kind"]] or artifacts
        require(len(artifacts) == 1 and messages[-1].get("success") is True, f"Missing {package} build evidence")
        return artifacts[0], elapsed

    target = {"identity": identity, "toolchain": {}, "os": platform.platform(), "cpu": platform.processor(),
              "generate": "xtask generate on deployed UHT shards; empty output then unchanged repeat",
              "compile": "cargo build -p rureal-engine (dev); empty target then fresh repeat; includes build.rs",
              "package": "Companion Development Game archive (all files); Editor dispatch is not Game timing",
              "sampling": {"cold": [1, 1], "hot": [11, 1000], "warmup": 200},
              "overrides": {key: value for key, value in env.items() if key.startswith("CARGO_PROFILE_DEV_")
                            or key in {"RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_INCREMENTAL", "CARGO_BUILD_JOBS"}}}
    try:
        corpus = out / "snapshot/Intermediate/Rureal/Reflection"
        evidence["editor"] = copy_corpus(project, args.reflection.resolve(strict=True), corpus)
        editor = evidence["editor"]["target"]
        target.update(ueBuildId=editor.get("ueBuildId"), triple=editor["targetTriple"],
                      profile=editor["profile"], features=editor["features"])
        for tool in ("cargo", "rustc", "rustfmt"):
            target["toolchain"][tool] = invoke(tool, tool, "--version")[0].strip()
        env["CARGO_TARGET_DIR"] = str(out / "tools")
        tool, _ = build("prepare", "xtask")
        executable = Path(tool["executable"]).resolve(strict=True)
        require(executable.is_relative_to(out / "tools"), "Unexpected xtask executable location")
        env["CARGO_TARGET_DIR"] = str(out / "generate")
        generated = out / "generate/rureal/generated.rs"
        for phase, marker in (("full", "changed"), ("unchanged", "unchanged")):
            label = "generate_" + phase
            text, elapsed = invoke(label, str(executable), "generate", "--project", str(out / "snapshot"))
            require(text.splitlines()[-1:] == ["content " + marker] and generated.stat().st_size > 0,
                    f"Unexpected {label} outcome")
            fingerprint = {"sha256": sha(generated), "mtime_ns": generated.stat().st_mtime_ns}
            require(fingerprint == evidence.setdefault("generated", fingerprint), "Unchanged output was rewritten")
            if phase == "full":
                receipt["generate_full_ms"] = elapsed
        env.update(CARGO_TARGET_DIR=str(out / "compile"), RUREAL_REFLECTION_DIR=str(corpus), RUREAL_WITH_EDITOR="1")
        # Neither a build that repeats binding generation nor a fresh cache hit isolates compile cost.
        for phase, fresh in (("with_codegen", False), ("unchanged", True)):
            label = "compile_" + phase
            artifact, _ = build(label, "rureal-engine", "--target", editor["targetTriple"])
            require(artifact["fresh"] is fresh, f"Unexpected Cargo fresh flag for {label}")
            products = [Path(path).resolve(strict=True) for path in artifact["filenames"] if path.endswith(".rlib")]
            require(len(products) == 1 and products[0].is_relative_to(out / "compile")
                    and products[0].stat().st_size > 0, "Expected an isolated rureal-engine rlib")
            bindings = engine_bindings(out)
            require(len(bindings) == 1 and sha(bindings[0]) == evidence["generated"]["sha256"],
                    "Cargo's actual generated bindings differ from the timed xtask output")
            product_hash = sha(products[0])
            require(evidence.setdefault("rlib_sha256", product_hash) == product_hash, "Unchanged artifact changed")

        if args.incremental_edit:
            edit = args.incremental_edit.resolve(strict=True)
            require(edit.is_relative_to(corpus.resolve()) and edit.is_file() and not edit.is_symlink(),
                    "Incremental edit must be a regular UHT shard inside the isolated reflection corpus")
            appended = args.incremental_append.encode("utf-8")
            require(bool(appended) and b"\0" not in appended, "Incremental append must be nonempty UTF-8 without NUL")
            original = edit.read_bytes()
            original_generated = evidence["generated"]["sha256"]
            try:
                edit.write_bytes(original + appended)
                text, elapsed = invoke("generate_incremental", str(executable), "generate", "--project", str(out / "snapshot"))
                require(text.splitlines()[-1:] == ["content changed"] and sha(generated) != original_generated,
                        "The prescribed edit did not invalidate generated output; do not record a no-op as incremental")
                receipt["generate_incremental_ms"] = elapsed
                incremental_generated = sha(generated)
                artifact, elapsed = build("compile_incremental", "rureal-engine", "--target", editor["targetTriple"])
                require(artifact["fresh"] is False, "Incremental build did not recompile; inspect Cargo reuse")
                bindings = engine_bindings(out)
                require(len(bindings) == 1 and sha(bindings[0]) == incremental_generated,
                        "Incremental Cargo bindings differ from the edited xtask output")
                receipt["compile_incremental_ms"] = elapsed
            finally:
                edit.write_bytes(original)
            text, _ = invoke("generate_restore", str(executable), "generate", "--project", str(out / "snapshot"))
            require(text.splitlines()[-1:] == ["content changed"] and sha(generated) == original_generated,
                    "Snapshot did not return to the original generated bindings after the incremental edit")
            target["incremental"] = {
                "edit": edit.relative_to(out).as_posix(),
                "append_sha256": hashlib.sha256(appended).hexdigest(),
                "restored": True,
            }
        require(args.cook_report is not None, "No companion Game Cook report supplied")
        receipt["package_bytes"] = archive_bytes(args.cook_report.resolve(strict=True), project, fields, evidence)
        require(sha(benchmark) == sha(copy) == receipt["benchmark_sha256"], "Benchmark was replaced during capture")
        if args.incremental_edit:
            receipt["reason"] = ("Incremental edit measured; UHT was not run. compile_full_ms is intentionally left "
                                "unmeasured because Cargo's full build reruns build.rs generation; do not substitute "
                                "total build time.")
        else:
            receipt["reason"] = ("No prescribed incremental edit; compile_full_ms is intentionally left unmeasured "
                                "because Cargo's full build includes build.rs generation; do not substitute total "
                                "build time.")
    except (OSError, ValueError, IndexError, TypeError, KeyError, AttributeError, subprocess.SubprocessError) as error:
        receipt["reason"] = f"{type(error).__name__}: {ascii(str(error))[1:-1]}"[:1024].strip()
    receipt["target_sha256"] = save_json(out / "Target.json", target)
    evidence["capture"] = dict(receipt)
    receipt["evidence_sha256"] = save_json(out / "Evidence.json", evidence)
    row = "\t".join(str(receipt.get(key, "")) for key in RECEIPT)
    text = "\t".join(RECEIPT) + "\n" + row + "\n"
    budget.rows(text, RECEIPT, "costs")
    temporary = out / "Cost.tmp"
    temporary.write_bytes(text.encode("utf-8"))
    temporary.replace(out / "Cost.tsv")
    print(f"{out / 'Cost.tsv'}: {receipt['status']} {receipt['reason']}")
    return 2


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--project", required=True, type=Path)
    parser.add_argument("--reflection", required=True, type=Path, help="Exact Editor UHT shard directory")
    parser.add_argument("--source-revision", required=True, help="Caller-recorded source commit, not inferred from HEAD")
    parser.add_argument("--cook-report", type=Path, help="Companion cook-package-evidence.json; absent means NotRun")
    parser.add_argument("--incremental-edit", type=Path,
                        help="Reviewed UHT shard inside the isolated reflection corpus; both edit options are required together")
    parser.add_argument("--incremental-append",
                        help="Reviewed UTF-8 text appended to --incremental-edit for the incremental capture")
    parser.add_argument("--output", required=True, type=Path, help="New directory outside project and Cook evidence")
    try:
        return collect(parser.parse_args())
    except (OSError, ValueError) as error:
        print(f"Cost capture unavailable: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())

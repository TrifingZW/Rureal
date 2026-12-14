"""M6-02: freeze pre-optimization evidence, then gate independent captures.

Python 3.10+, standard library only. See RurealBenchmarkBudget.zh-CN.md for
measurement boundaries, the reviewed plan, input schemas and exit codes.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
from datetime import datetime, timezone
from decimal import Decimal, localcontext
import hashlib
import json
import os
from pathlib import Path
import re
import stat
from statistics import median
import sys
import tempfile
import unicodedata


BENCHMARK = (
    "identity workload implementation phase samples iterations p50_ns p95_ns "
    "allocs_per_call bytes_copied_per_call status reason"
).split()
PLAN = "identity workload implementation frame hot_samples hot_iterations".split()
COSTS = (
    "generate_full_ms", "generate_incremental_ms", "compile_full_ms",
    "compile_incremental_ms", "package_bytes",
)
PROVENANCE = (
    "identity target_sha256 source_revision run_id captured_utc benchmark_sha256 evidence_sha256"
).split()
COST_TABLE = [*PROVENANCE, *COSTS, "status", "reason"]
# Match RsBenchmark.cpp's suite=2. Dropping the same row from every capture
# AND the plan must not make the current M6-01 matrix look complete.
SMALL = {"noop", "i32_identity", "i32_ref", "i32_out", "i32_mixed"}
SUITE2_WORKLOADS = SMALL | {
    "fstring_identity", "fstring_out", "matrix_identity", "string_array_ref", "batch_i32_ref_64",
}
SUITE2_IMPLEMENTATIONS = {"Native", "Rust", "Blueprint", "UnrealSharp", "RustFastPath"}
P95 = "p95_ns"
ALLOC = "allocs_per_call"
ALLOCATION_UNAVAILABLE = (
    "per-call allocation/copy counters unavailable: no whole-call ProcessEvent probe can be attributed under the current ABI"
)
MIN_BASELINES, MIN_CANDIDATES, MAX_RUNS = 5, 3, 32
MAX_TSV = 256 * 1024
MAX_BUDGET = 64 * 1024 * 1024
POLICY = "rureal-m6-02/v1"
CONTEXT_ONLY = ["cold timings", "hot p50_ns", "cold allocations", "other-frame allocations", "bytes_copied_per_call"]
# A veto on noisy inputs, never a tolerance added to a measured budget.
MAX_RELATIVE_RANGE = Decimal("0.05")
RECOLLECT = "M6-01: fix the capture or instrumentation and collect a complete independent series."
REVIEW = "M6-02: review the original plan, target and pinned pre-optimization evidence; do not edit limits."

# A budget exceedance is not a pass until the bottleneck is located. These are
# evidence requests, not claims that the cited trace has been captured.
REQUIRED_EVIDENCE = {
    P95: [
        "matched hot dispatch trace for the same workload and implementation",
        "layout/cache hit-miss counters from both ends",
        "marshaling and allocation stacks inside the timed loop",
    ],
    ALLOC: [
        "post-warmup allocation stacks covering every timed call",
        "frame reuse snapshot for the same function and generation",
        "marshaling sites that allocate or copy per call",
    ],
    "bytes_copied_per_call": [
        "cross-boundary copy trace for the same workload and implementation",
        "source/destination spans and owning storage for every copy",
    ],
    "package_bytes": [
        "sorted staged file inventory diff",
        "symbol/debug file diff for the same target",
        "list of emitted direct or batched bindings",
    ],
    "generate_full_ms": [
        "UHT/generator command, cache state and log diff",
        "rewritten output hashes and invalidation reason",
    ],
    "generate_incremental_ms": [
        "prescribed edit, prior state and rewritten output hashes",
        "UHT/generator cache and log diff for the same edit",
    ],
    "compile_full_ms": [
        "recompiled unit list and command line",
        "separation of build-script generation from compilation",
    ],
    "compile_incremental_ms": [
        "recompiled unit list after the prescribed edit",
        "build-script and Cargo invalidation reason",
    ],
}

Case = tuple[str, str]  # workload, implementation
Metric = tuple[str, str, str]  # empty workload and implementation denote a build cost


@dataclass(frozen=True)
class Plan:
    identity: str
    cases: dict[Case, tuple[str, int, int]]


@dataclass
class Run:
    stamp: dict[str, str]
    values: dict[Metric, Decimal]
    hot: dict[Case, dict]
    unknown: set[tuple[str, str, str, str]]
    # Retain exact UTF-8 text including optional BOM and original line endings.
    inputs: tuple[str, str]


class Blocked(ValueError):
    """No verdict is possible; preserve per-row blockers rather than skipping them."""

    def __init__(self, issues: list[dict]):
        self.issues = issues
        super().__init__(issues[0]["reason"])


def require(condition: bool, reason: str) -> None:
    if not condition:
        raise ValueError(reason)


def issue(reason: str, action: str = RECOLLECT, **context) -> dict:
    metric = context.get("metric")
    evidence = REQUIRED_EVIDENCE.get(metric, []) if isinstance(metric, str) else []
    return {**context, "reason": reason, "nextAction": action, "requiredEvidence": list(evidence)}


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def encode(data: object) -> bytes:
    # Byte equality also distinguishes JSON true/1, duplicate members and unknown fields.
    return (json.dumps(data, sort_keys=True, ensure_ascii=True, allow_nan=False,
                       separators=(",", ":")) + "\n").encode("ascii")


def read(path: Path, limit: int = MAX_TSV) -> bytes:
    require(stat.S_ISREG(path.stat().st_mode), f"{path}: expected a regular file")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    require(0 < len(data) <= limit, f"{path}: empty or too large")
    return data


def rows(text: str, columns: list[str], name: str) -> list[dict[str, str]]:
    """Literal tabs, no CSV quoting, trimming, case folding or column recovery."""
    require(type(text) is str and 0 < len(text.encode()) <= MAX_TSV, f"{name}: invalid input size")
    lines = text.removeprefix("\ufeff").replace("\r\n", "\n").removesuffix("\n").split("\n")
    require(lines[0] == "\t".join(columns), f"{name}: wrong header; expected {columns}")
    require(2 <= len(lines) <= 1025, f"{name}: expected 1..1024 records")
    result = []
    for index, line in enumerate(lines[1:], 2):
        fields = line.split("\t")
        where = f"{name}:{index}"
        require(len(fields) == len(columns), f"{where}: wrong number of fields")
        for field in fields:
            require(field == field.strip() and not any(
                unicodedata.category(c) in {"Cc", "Cf", "Zl", "Zp"} for c in field
            ), f"{where}: whitespace padding or control character")
        result.append(dict(zip(columns, fields, strict=True)))
    return result


def label(text: str, field: str) -> str:
    placeholders = {"", "-", "?", "n/a", "na", "none", "null", "unknown", "notrun", "nan", "absent"}
    require(text.strip() == text and text.casefold() not in placeholders,
            f"{field}: missing or placeholder")
    return text


def hex_id(text: str, length: int, field: str) -> str:
    require(bool(re.fullmatch(rf"[0-9a-f]{{{length}}}", text)) and int(text, 16) != 0,
            f"{field}: expected a nonzero {length}-digit lower-case hex value")
    return text


def count(text: str, field: str, maximum: int = 2**31 - 1) -> int:
    require(bool(re.fullmatch(r"[1-9][0-9]{0,18}", text)) and int(text) <= maximum,
            f"{field}: expected a positive integer <= {maximum}")
    return int(text)


def number(text: str, field: str, *, allow_zero: bool = False) -> Decimal:
    # Never coerce an unknown counter to zero, nor round away a fractional allocation.
    require(bool(re.fullmatch(r"(?:0|[1-9][0-9]{0,14})(?:\.[0-9]{1,9})?", text)),
            f"{field}: missing or invalid fixed-point measurement")
    value = Decimal(text)
    require(allow_zero or value > 0, f"{field}: expected a positive measurement")
    return value


def fmt(value: Decimal) -> str:
    return format(value.normalize(), "f")


def suite2_plan(identity: str) -> str:
    """Use the producer's declared matrix, never infer coverage from successful rows."""
    require(identity.endswith(";suite=2") and not any(c in identity for c in "\t\r\n"),
            "expected the complete suite=2 identity")
    return "\t".join(PLAN) + "\n" + "".join(
        f"{identity}\t{workload}\t{impl}\t{'small' if workload in SMALL else 'other'}\t11\t1000\n"
        for workload in sorted(SUITE2_WORKLOADS) for impl in sorted(SUITE2_IMPLEMENTATIONS))


def parse_plan(text: str) -> Plan:
    entries = rows(text, PLAN, "plan")
    require(len(entries) <= 512, "plan: expected at most 512 cold/hot pairs")
    identity = label(entries[0]["identity"], "identity")
    suite2 = "suite=2" in identity.split(";")
    if suite2:
        names = "machine ue platform arch configuration target project rust suite".split()
        fields = [field.partition("=") for field in identity.split(";")]
        require([key for key, _, _ in fields] == names, "plan: malformed suite=2 identity")
        for key, _, value in fields:
            label(value, key)
    cases = {}
    frames = {}
    for row in entries:
        require(row["identity"] == identity, "plan: mixed target identities")
        workload = label(row["workload"], "workload")
        case = (workload, label(row["implementation"], "implementation"))
        require(case not in cases, f"plan: duplicate {case}")
        frame = row["frame"]
        require(frame in ("small", "other") and frames.setdefault(workload, frame) == frame,
                f"plan: invalid or inconsistent frame for {case}")
        samples = count(row["hot_samples"], "hot_samples")
        iterations = count(row["hot_iterations"], "hot_iterations")
        require(samples >= 11 and iterations >= 1000, f"plan: insufficient hot sampling for {case}")
        require(workload not in SMALL or frame == "small", f"plan: missing small-frame gate for {case}")
        cases[case] = (frame, samples, iterations)
    require("small" in frames.values(), "plan: no small-frame workload")
    if suite2:
        required = {(w, i) for w in SUITE2_WORKLOADS for i in SUITE2_IMPLEMENTATIONS}
        require(set(cases) == required, f"suite=2: plan matrix mismatch: {sorted(required ^ set(cases))}")
        for workload, frame in frames.items():
            require((workload in SMALL) == (frame == "small"), f"suite=2: incorrect frame for {workload}")
    return Plan(identity, cases)


def utc_now() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def validate_utc(value: str) -> None:
    require(type(value) is str and bool(re.fullmatch(
        r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z", value
    )), "expected UTC time YYYY-MM-DDTHH:MM:SSZ")
    datetime.strptime(value, "%Y-%m-%dT%H:%M:%SZ")


def measured(row: dict[str, str]) -> None:
    if row["status"] == "NotRun":
        raise ValueError("NotRun: " + label(row["reason"], "NotRun reason"))
    require(row["status"] == "Measured", "expected Measured or NotRun")
    reason = row["reason"]
    if ALLOC in row:
        counters_blank = not row[ALLOC] and not row["bytes_copied_per_call"]
        require(not reason or (counters_blank and reason == ALLOCATION_UNAVAILABLE),
                "Measured record has an unreviewed reason: " + reason)
    else:
        require(not reason, "Measured record has an unreviewed reason: " + reason)


def parse_costs(text: str, benchmark: str, plan: Plan) -> tuple[dict, dict[Metric, Decimal]]:
    entries = rows(text, COST_TABLE, "costs")
    require(len(entries) == 1, "costs: expected exactly one capture")
    row = entries[0]
    require(row["identity"] == plan.identity, "costs: target identity mismatch")
    require(row["benchmark_sha256"] == digest(benchmark.encode()), "costs: benchmark_sha256 mismatch")
    for key in ("target_sha256", "evidence_sha256", "run_id"):
        hex_id(row[key], 32 if key == "run_id" else 64, key)
    revision = row["source_revision"]
    hex_id(revision, 40 if len(revision) == 40 else 64, "source_revision")
    validate_utc(row["captured_utc"])
    measured(row)
    values = {}
    for key in COSTS:
        values["", "", key] = (Decimal(count(row[key], key, 2**63 - 1))
                               if key == "package_bytes" else number(row[key], key))
    stamp = {key: row[key] for key in PROVENANCE}
    stamp["cost_sha256"] = digest(text.encode())
    return stamp, values


def parse_run(plan: Plan, benchmark: str, costs: str) -> Run:
    issues = []
    try:
        stamp, values = parse_costs(costs, benchmark, plan)
    except ValueError as exc:
        # A missing build measurement should not hide an unavailable UE fixture.
        issues.append(issue(str(exc), phase="build"))
        stamp, values = {}, {}
    expected = {(*case, phase) for case in plan.cases for phase in ("cold", "hot")}
    seen = set()
    hot = {}
    unknown = set()
    for row in rows(benchmark, BENCHMARK, "benchmark"):
        workload, impl, phase = row["workload"], row["implementation"], row["phase"]
        key = (workload, impl, phase)
        try:
            require(row["identity"] == plan.identity, "benchmark: target identity mismatch")
            require(key not in seen, "duplicate benchmark key")
            seen.add(key)
            require(key in expected, "unexpected workload, implementation or phase")
            measured(row)
            frame, samples, iterations = plan.cases[workload, impl]
            shape = (count(row["samples"], "samples"), count(row["iterations"], "iterations"))
            required = (samples, iterations) if phase == "hot" else (1, 1)
            require(shape == required, f"expected samples/iterations {required}, observed {shape}")
            p50 = number(row["p50_ns"], "p50_ns")
            p95 = number(row[P95], P95)
            require(p50 <= p95 and (shape[0] > 1 or p50 == p95), "inconsistent P50/P95")
            for counter in (ALLOC, "bytes_copied_per_call"):
                gated = counter == ALLOC and phase == "hot" and frame == "small"
                if gated or row[counter]:
                    value = number(row[counter], counter, allow_zero=True)
                    if gated:
                        values[workload, impl, ALLOC] = value
                else:
                    unknown.add((*key, counter))
            if phase == "hot":
                values[workload, impl, P95] = p95
                hot[workload, impl] = {
                    "p50_ns": fmt(p50), P95: fmt(p95), ALLOC: row[ALLOC] or None,
                    "bytes_copied_per_call": row["bytes_copied_per_call"] or None,
                }
        except ValueError as exc:
            issues.append(issue(str(exc), workload=workload, implementation=impl, phase=phase))
    for workload, impl, phase in sorted(expected - seen):
        issues.append(issue("missing benchmark row", workload=workload, implementation=impl, phase=phase))
    if issues:
        raise Blocked(issues)
    # Changing BOM, row order, decimals, cold results or the cost receipt cannot
    # turn one hot timing matrix into several independent measurements.
    stamp["hot_sha256"] = digest(encode(sorted(
        (*case, data["p50_ns"], data[P95]) for case, data in hot.items())))
    return Run(stamp, values, hot, unknown, (benchmark, costs))


def series(plan: Plan, inputs: list, baseline: list[Run] | None = None) -> list[Run]:
    minimum = MIN_BASELINES if baseline is None else MIN_CANDIDATES
    require(minimum <= len(inputs) <= MAX_RUNS, f"expected {minimum}..{MAX_RUNS} independent runs")
    runs = []
    issues = []
    for index, pair in enumerate(inputs, 1):
        try:
            require(type(pair) in (list, tuple) and len(pair) == 2 and all(type(x) is str for x in pair),
                    "expected a benchmark and a cost TSV")
            runs.append(parse_run(plan, *pair))
        except Blocked as exc:
            issues.extend({"input": index, **item} for item in exc.issues)
        except ValueError as exc:
            issues.append(issue(str(exc), input=index))
    if issues:
        raise Blocked(issues)
    runs.sort(key=lambda r: r.stamp["captured_utc"])
    all_runs = (baseline or []) + runs
    for key in ("run_id", "captured_utc", "benchmark_sha256", "hot_sha256", "evidence_sha256"):
        seen = set()
        for run in all_runs:
            value = run.stamp[key]
            require(value not in seen, f"{run.stamp['run_id']}: duplicate/replayed {key}: {value}")
            seen.add(value)
    for run in all_runs[1:]:
        changed = run.unknown ^ all_runs[0].unknown
        require(not changed, f"{run.stamp['run_id']}: counter coverage changed: {sorted(changed)}")
    require(len({r.stamp["target_sha256"] for r in all_runs}) == 1, "target_sha256 mismatch")
    require(len({r.stamp["source_revision"] for r in runs}) == 1, "mixed source revisions in series")
    require(runs[-1].stamp["captured_utc"] <= utc_now(), "future capture timestamp")
    return runs


def location(key: Metric) -> dict:
    workload, impl, metric = key
    if not workload:
        return {"metric": metric, "phase": "build"}
    return {"metric": metric, "phase": "hot", "workload": workload, "implementation": impl}


def follow_up(metric: str) -> str:
    if metric == P95:
        return "M6-03: trace matched hot dispatch, layout/cache misses and marshaling; isolate and rerun."
    if metric == ALLOC:
        return "M6-03: capture post-warmup allocation stacks; inspect frame reuse and marshaling, then rerun."
    if metric == "package_bytes":
        return "M6-04: diff staged file sizes, symbols and emitted fast paths; remove unproven growth and repack."
    if metric.startswith("generate_"):
        return "M6-04: diff UHT/generator timings and rewritten outputs; narrow invalidation and recapture."
    return "M6-04: inspect UBT/Cargo timings, rebuilt units and generated code; isolate and recapture."


def derive(runs: list[Run]) -> tuple[list[dict], dict[Metric, Decimal]]:
    """No tuning knobs. A candidate is never an input to the noise estimator."""
    limits = {}
    evidence = []
    issues = []
    for key in sorted(runs[0].values):
        metric = key[2]
        samples = [run.values[key] for run in runs]
        center = median(samples)
        mad = median([abs(x - center) for x in samples])
        spread = max(samples) - min(samples)
        if metric == ALLOC:
            # Existing allocations are debt, not an allowance for the optimized code.
            limit = Decimal(0)
        elif metric == "package_bytes":
            limit = center
            if spread:
                issues.append(issue("package_bytes varies between baseline builds", follow_up(metric),
                                    **location(key), observed=list(map(fmt, samples))))
        else:
            if spread > center * MAX_RELATIVE_RANGE:
                issues.append(issue("unstable baseline: range exceeds 5% of median; no budget frozen",
                                    "M6-01: isolate host load, cache state and clock drift; repeat the entire baseline.",
                                    **location(key), observed=list(map(fmt, samples))))
            limit = min(max(samples), center + mad)
        limits[key] = limit
        evidence.append({**location(key), "baseline": list(map(fmt, samples)), "median": fmt(center),
                         "mad": fmt(mad), "noise": fmt(limit - center) if metric != ALLOC else "0",
                         "limit": fmt(limit)})
    if issues:
        raise Blocked(issues)
    return evidence, limits


def compare(runs: list[Run], limits: dict[Metric, Decimal], *, debt: bool = False) -> list[dict]:
    """Every capture must fit; no averaging away a slow run or a fractional allocation."""
    failures = []
    for run in runs:
        for key, limit in limits.items():
            metric = key[2]
            actual = run.values[key]
            if actual > limit and (not debt or metric == ALLOC):
                failures.append(issue(
                    f"{metric} exceeds {'zero-allocation target' if metric == ALLOC else 'frozen limit'}",
                    follow_up(metric), **location(key), run_id=run.stamp["run_id"],
                    actual=fmt(actual), limit=fmt(limit), excess=fmt(actual - limit),
                    hotContext=run.hot.get(key[:2])))
    return failures


def freeze(plan_text: str, inputs: list, frozen_utc: str) -> tuple[dict, list[Run], dict[Metric, Decimal]]:
    plan = parse_plan(plan_text)
    runs = series(plan, inputs)
    validate_utc(frozen_utc)
    require(runs[-1].stamp["captured_utc"] < frozen_utc <= utc_now(), "invalid baseline/freeze chronology")
    evidence, limits = derive(runs)
    debt = compare(runs, limits, debt=True)
    document = {
        "policy": POLICY, "contextOnly": CONTEXT_ONLY, "result": "FrozenWithDebt" if debt else "Frozen",
        "identity": plan.identity, "plan_sha256": digest(plan_text.encode()), "frozen_utc": frozen_utc,
        "unknownCounters": sorted(runs[0].unknown),
        "runs": [run.stamp for run in runs], "metrics": evidence, "issues": debt,
        "inputs": {"plan": plan_text, "runs": [run.inputs for run in runs]},
    }
    return document, runs, limits


def budget_object(data: bytes) -> dict:
    raw = json.loads(data.decode("ascii"))
    require(type(raw) is dict and type(raw.get("frozen_utc")) is str and type(raw.get("inputs")) is dict,
            "missing frozen evidence")
    return raw


def load_budget(data: bytes, pin: str) -> tuple[dict, list[Run], dict[Metric, Decimal]]:
    """The pin comes from review, not a sidecar supplied with candidate captures."""
    require(digest(data) == hex_id(pin, 64, "budget_sha256"), "frozen budget SHA-256 mismatch")
    raw = budget_object(data)
    inputs = raw["inputs"]
    require(type(inputs.get("plan")) is str and type(inputs.get("runs")) is list,
            "invalid frozen input types")
    document, runs, limits = freeze(inputs["plan"], inputs["runs"], raw["frozen_utc"])
    require(encode(document) == data, "budget does not match canonical recomputation from baseline evidence")
    return document, runs, limits


def publish(path: Path, data: bytes) -> None:
    """Atomic create-only publication. An identical rerun leaves the file untouched."""
    require(len(data) <= MAX_BUDGET, "frozen budget too large")
    stream = tempfile.NamedTemporaryFile(dir=path.parent, delete=False)
    temp = Path(stream.name)
    try:
        with stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        try:
            os.link(temp, path)
        except FileExistsError:
            require(not path.is_symlink() and read(path, MAX_BUDGET) == data,
                    f"{path}: refusing to replace an existing budget or input")
    finally:
        temp.unlink()


def execute(args: argparse.Namespace) -> tuple[int, dict]:
    pairs = [(read(bench).decode(), read(cost).decode()) for bench, cost in args.run]
    if args.mode == "freeze":
        # Reusing a path may only reproduce the exact first freeze, timestamp included.
        prior = read(args.budget, MAX_BUDGET) if args.budget.exists() else None
        frozen_utc = budget_object(prior)["frozen_utc"] if prior else utc_now()
        plan_text = read(args.plan).decode() if args.plan else suite2_plan(args.suite2_identity)
        document, _, _ = freeze(plan_text, pairs, frozen_utc)
        data = encode(document)
        if prior is None:
            publish(args.budget, data)
        else:
            require(not args.budget.is_symlink() and prior == data, "refusing to replace an existing budget")
        report = {key: value for key, value in document.items() if key != "inputs"}
        report["budget_sha256"] = digest(data)
        return (1 if report["issues"] else 0), report

    document, baseline, limits = load_budget(read(args.budget, MAX_BUDGET), args.budget_sha256)
    runs = series(parse_plan(document["inputs"]["plan"]), pairs, baseline)
    require(runs[0].stamp["captured_utc"] > document["frozen_utc"], "candidate must be newer than the freeze")
    issues = compare(runs, limits)
    metrics = [{**entry, "candidate": [fmt(run.values[key]) for run in runs]}
               for key, entry in zip(sorted(limits), document["metrics"], strict=True)]
    return (1 if issues else 0), {
        "policy": POLICY, "contextOnly": CONTEXT_ONLY, "result": "Regressed" if issues else "Passed",
        "identity": document["identity"], "budget_sha256": args.budget_sha256,
        "baselineRuns": document["runs"], "baselineResult": document["result"],
        "frozen_utc": document["frozen_utc"], "runs": [run.stamp for run in runs],
        "unknownCounters": document["unknownCounters"], "metrics": metrics, "issues": issues,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    modes = parser.add_subparsers(dest="mode", required=True)
    for mode in ("freeze", "check"):
        command = modes.add_parser(mode, allow_abbrev=False)
        command.add_argument("--budget", required=True, type=Path)
        command.add_argument("--run", required=True, action="append", nargs=2,
                             type=Path, metavar=("BENCHMARK_TSV", "COST_TSV"))
        if mode == "freeze":
            plan = command.add_mutually_exclusive_group(required=True)
            plan.add_argument("--plan", type=Path, help="predeclared case/shape matrix TSV")
            plan.add_argument("--suite2-identity", help="expected exact identity for the built-in UE suite=2 matrix")
        else:
            command.add_argument("--budget-sha256", required=True)
    args = parser.parse_args(argv)
    try:
        require(len(args.run) <= MAX_RUNS, f"too many captures; maximum {MAX_RUNS}")
        with localcontext() as context:
            context.prec = 48
            code, report = execute(args)
    except Blocked as exc:
        code, report = 2, {"result": "Blocked", "issues": exc.issues}
    except (ValueError, OSError, RecursionError) as exc:
        code, report = 2, {"result": "Blocked", "issues": [issue(str(exc), REVIEW)]}
    sys.stdout.write(encode({"mode": args.mode, **report}).decode("ascii"))
    return code


if __name__ == "__main__":
    raise SystemExit(main())

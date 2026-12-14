"""Offline contract tests. Every capture here is synthetic, never release evidence."""

from contextlib import redirect_stdout
import hashlib
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import RurealBenchmarkBudget as gate


TARGET = "test-host/UE-test/Win64/Development/Editor"
PLAN = (
    "identity\tworkload\timplementation\tframe\thot_samples\thot_iterations\n"
    f"{TARGET}\tnoop\tRust\tsmall\t11\t1000\n"
    f"{TARGET}\tnoop\tNative\tsmall\t11\t1000\n"
    f"{TARGET}\tfstring_identity\tRust\tother\t11\t1000\n"
)
HEADER = (
    "identity\tworkload\timplementation\tphase\tsamples\titerations\tp50_ns\tp95_ns\t"
    "allocs_per_call\tbytes_copied_per_call\tstatus\treason\n"
)
COST_HEADER = (
    "identity\ttarget_sha256\tsource_revision\trun_id\tcaptured_utc\tbenchmark_sha256\tevidence_sha256\t"
    "generate_full_ms\tgenerate_incremental_ms\tcompile_full_ms\tcompile_incremental_ms\tpackage_bytes\tstatus\treason\n"
)
FREEZE = "2024-01-01T00:00:10Z"
CHECK = "2024-01-01T00:00:20Z"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def benchmark(n, **hot):
    """The first five P95s are 98..102; the next series hits the exact limit."""
    first = dict(zip(HEADER.rstrip().split("\t"), [
        TARGET, "noop", "Rust", "hot", "11", "1000", str(50 + n),
        str(97 + n if n <= 5 else 101), "0", "", "Measured", "",
    ], strict=True))
    first.update(hot)
    cold = "cold\t1\t1\t20.000\t20.000\t\t\tMeasured\t\n"
    return (HEADER + "\t".join(first.values()) + "\n" +
            f"{TARGET}\tnoop\tRust\t{cold}"
            f"{TARGET}\tnoop\tNative\t{cold}"
            f"{TARGET}\tnoop\tNative\thot\t11\t1000\t10\t11\t0.000\t0\tMeasured\t\n"
            f"{TARGET}\tfstring_identity\tRust\t{cold}"
            f"{TARGET}\tfstring_identity\tRust\thot\t11\t1000\t80\t300\t\t64\tMeasured\t\n")


def pair(n, text=None, **cost):
    if text is None:
        text = benchmark(n)
    row = dict(zip(COST_HEADER.rstrip().split("\t"), [
        TARGET, "a" * 64, ("b" if n <= 5 else "c") * 40, f"{n:032x}",
        f"2024-01-01T00:00:{n:02d}Z", sha(text.encode()), f"{n + 100:064x}",
        "10.01", "5.5", "200", "17.125", "9007199254740993", "Measured", "",
    ], strict=True))
    row.update(cost)
    return text, COST_HEADER + "\t".join(row.values()) + "\n"


def baseline():
    return [pair(i) for i in range(1, 6)]


class BudgetTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.path = self.root / "budget.json"
        self.plan = self.root / "plan.tsv"
        self.plan.write_bytes(PLAN.encode())
        self.pin = None

    def cli(self, mode, pairs, expected=0, now=None, identity=None):
        args = [mode, "--budget", str(self.path)]
        if mode == "freeze":
            args += ["--suite2-identity", identity] if identity else ["--plan", str(self.plan)]
        else:
            args += ["--budget-sha256", self.pin]
        for i, capture in enumerate(pairs):
            args.append("--run")
            for j, data in enumerate(capture):
                path = self.root / f"{i}-{j}.tsv"
                path.write_bytes(data.encode() if isinstance(data, str) else data)
                args.append(str(path))
        out = io.StringIO()
        clock = now or (FREEZE if mode == "freeze" else CHECK)
        with redirect_stdout(out), patch.object(gate, "utc_now", return_value=clock):
            status = gate.main(args)
        report = json.loads(out.getvalue())
        self.assertEqual(status, expected, report)
        if expected == 2:
            self.assertEqual(report["result"], "Blocked")
            self.assertTrue(report["issues"][0]["nextAction"])
        elif mode == "freeze":
            self.pin = report["budget_sha256"]
            self.assertEqual(self.pin, sha(self.path.read_bytes()))
        return report

    def test_freeze_repeat_check_and_no_overwrite(self):
        inputs = baseline()
        inputs[0] = pair(1, "\ufeff" + benchmark(1).replace("\n", "\r\n"))
        frozen = self.cli("freeze", inputs)
        self.assertEqual(frozen["result"], "Frozen")
        p95 = next(x for x in frozen["metrics"] if x["metric"] == "p95_ns" and
                   x["workload"] == "noop" and x["implementation"] == "Rust")
        self.assertEqual((p95["median"], p95["noise"], p95["limit"]), ("100", "1", "101"))
        original = self.path.read_bytes()
        with patch.object(gate.os, "link", side_effect=AssertionError("unexpected rewrite")):
            self.assertEqual(frozen, self.cli("freeze", inputs[::-1], now=CHECK))
        self.cli("freeze", [pair(1)] + inputs[1:], 2)
        cold_only = benchmark(11).replace("20.000", "99999.000")
        report = self.cli("check", [pair(13), pair(11, cold_only), pair(12)])
        self.assertEqual(report["result"], "Passed")
        self.assertEqual(report["issues"], [])
        self.assertEqual(original, self.path.read_bytes())

    def test_no_partial_file_when_publication_fails(self):
        with patch.object(gate.os, "link", side_effect=OSError("publication failed")):
            self.cli("freeze", baseline(), 2)
        self.assertFalse(self.path.exists())
        self.assertEqual(len(list(self.root.iterdir())), 11)  # plan + 5 independent TSV pairs

    def test_one_bad_run_cannot_be_averaged_out(self):
        self.cli("freeze", baseline())
        slow = benchmark(12, p95_ns="101.000000001", allocs_per_call="0.0001")
        regressed = pair(12, slow, generate_full_ms="10.02", generate_incremental_ms="5.51",
                         compile_full_ms="201", compile_incremental_ms="17.126",
                         package_bytes="9007199254740994")
        report = self.cli("check", [pair(11), regressed, pair(13)], 1)
        self.assertEqual(report["result"], "Regressed")
        issues = {entry["metric"]: entry for entry in report["issues"]}
        self.assertEqual(set(issues), {*gate.COSTS, "p95_ns", "allocs_per_call"})
        self.assertEqual(issues["package_bytes"]["excess"], "1")
        self.assertEqual(issues["p95_ns"]["excess"], "0.000000001")
        self.assertEqual(issues["allocs_per_call"]["limit"], "0")
        self.assertEqual(issues["p95_ns"]["hotContext"]["allocs_per_call"], "0.0001")
        self.assertIsNone(issues["p95_ns"]["hotContext"]["bytes_copied_per_call"])
        for entry in issues.values():
            self.assertEqual(entry["run_id"], f"{12:032x}")
            self.assertTrue(entry["reason"] and entry["nextAction"])
        self.assertTrue(issues["p95_ns"]["requiredEvidence"])
        self.assertTrue(any("allocation" in item for item in issues["allocs_per_call"]["requiredEvidence"]))
        self.assertTrue(any("inventory" in item for item in issues["package_bytes"]["requiredEvidence"]))

    def test_small_frame_baseline_debt_does_not_buy_any_allowance(self):
        inputs = [pair(n, benchmark(n, allocs_per_call="2")) for n in range(1, 6)]
        result = self.cli("freeze", inputs, 1)
        self.assertEqual(result["result"], "FrozenWithDebt")
        self.assertEqual(len(result["issues"]), 5)
        self.cli("check", [pair(11), pair(12, benchmark(12, allocs_per_call="1")), pair(13)], 1)
        self.cli("check", [pair(11), pair(12), pair(13)])

    def test_no_manual_floor_and_no_outlier_allowance(self):
        inputs = [pair(n, benchmark(n, p95_ns="104" if n == 5 else "100")) for n in range(1, 6)]
        self.cli("freeze", inputs)
        report = self.cli("check", [pair(11), pair(12), pair(13)], 1)
        self.assertEqual([x["limit"] for x in report["issues"]], ["100"] * 3)

    def test_noise_band_boundary_rejects_beyond_five_percent(self):
        def spread(last):
            return [pair(n, benchmark(n, p95_ns=str(last) if n == 5 else "100"))
                    for n in range(1, 6)]

        # 6% 全距直接阻断，且不落盘一个看似可用的预算。
        report = self.cli("freeze", spread(106), 2)
        self.assertIn("unstable baseline", report["issues"][0]["reason"])
        self.assertFalse(self.path.exists())
        # 恰好 5% 是拒收门槛而不是放宽容差：允许冻结，但不把上限抬到 105。
        frozen = self.cli("freeze", spread(105))
        self.assertEqual(frozen["result"], "Frozen")
        p95 = next(x for x in frozen["metrics"] if x["metric"] == "p95_ns"
                   and x["workload"] == "noop" and x["implementation"] == "Rust")
        self.assertEqual(p95["limit"], "100")

    def test_unmeasured_small_frame_allocations_never_freeze_as_zero(self):
        inputs = [pair(n, benchmark(n, allocs_per_call="")) for n in range(1, 6)]
        report = self.cli("freeze", inputs, 2)
        self.assertIn("allocs_per_call", report["issues"][0]["reason"])
        self.assertFalse(self.path.exists())

    def test_candidate_exceedance_is_never_saved_as_debt(self):
        self.cli("freeze", baseline())
        slow = pair(11, benchmark(11, p95_ns="101.5"))
        report = self.cli("check", [slow, pair(12), pair(13)], 1)
        self.assertEqual(report["result"], "Regressed")
        self.assertNotEqual(report["result"], "FrozenWithDebt")
        issue = next(x for x in report["issues"] if x["metric"] == "p95_ns")
        self.assertEqual((issue["workload"], issue["implementation"]), ("noop", "Rust"))
        self.assertTrue(issue["reason"] and issue["nextAction"] and issue["requiredEvidence"])

    def test_short_noisy_or_mixed_series_never_publish(self):
        for inputs in [baseline()[:4], baseline()[:4] + [pair(1)],
                       baseline()[:4] + [pair(5, benchmark(5, p95_ns="130"))],
                       baseline()[:4] + [pair(5, compile_incremental_ms="19")],
                       baseline()[:4] + [pair(5, package_bytes="9007199254740994")],
                       baseline()[:4] + [pair(5, source_revision="a" * 40)],
                       baseline()[:4] + [pair(5, target_sha256="b" * 64)]]:
            with self.subTest(last=inputs[-1][1]):
                self.cli("freeze", inputs, 2)
                self.assertFalse(self.path.exists())

    def test_reject_earlier_future_duplicate_and_disguised_replays(self):
        self.cli("freeze", baseline())
        lines = benchmark(1, p95_ns="98.000").splitlines()
        replay = "\ufeff" + "\r\n".join([lines[0], *reversed(lines[1:])])
        for first in [pair(1), pair(9), pair(10), pair(21), pair(11, replay),
                      pair(11, run_id=f"{1:032x}"), pair(11, evidence_sha256=f"{101:064x}"),
                      pair(11, target_sha256="c" * 64), pair(11, source_revision="d" * 40),
                      pair(11, captured_utc="2024-01-01T00:00:12Z"), pair(12)]:
            with self.subTest(cost=first[1]):
                self.cli("check", [first, pair(12), pair(13)], 2)
        self.cli("check", [pair(11), pair(12)], 2)

    def test_pinned_digest_and_canonical_recomputation_are_both_required(self):
        self.cli("freeze", baseline())
        original = self.path.read_bytes()
        document = json.loads(original)
        document["metrics"][0]["limit"] = "999999"
        modified = gate.encode(document)
        self.path.write_bytes(modified)
        candidates = [pair(11), pair(12), pair(13)]
        self.cli("check", candidates, 2)
        self.pin = sha(modified)
        self.cli("check", candidates, 2)
        duplicate = b'{"policy":"conflict",' + original[1:]
        with self.assertRaises(ValueError):
            gate.load_budget(duplicate, sha(duplicate))

    def test_unknown_context_is_explicit_and_counter_loss_blocks_comparison(self):
        report = self.cli("freeze", baseline())
        self.assertIn(["noop", "Rust", "hot", "bytes_copied_per_call"], report["unknownCounters"])
        lost = benchmark(11).replace("\t64\tMeasured", "\t\tMeasured")
        self.cli("check", [pair(11, lost), pair(12), pair(13)], 2)

    def test_not_run_reasons_are_not_lost(self):
        skipped = benchmark(11, status="NotRun", reason="missing equivalent fixture", samples="",
                            iterations="", p50_ns="", p95_ns="", allocs_per_call="")
        self.cli("freeze", baseline())
        report = self.cli("check", [pair(11, skipped), pair(12), pair(13)], 2)
        self.assertIn("missing equivalent fixture", report["issues"][0]["reason"])
        self.assertEqual(report["issues"][0]["workload"], "noop")
        both = pair(11, skipped, status="NotRun", reason="no clean build")
        report = self.cli("check", [both, pair(12), pair(13)], 2)
        self.assertEqual({item["phase"] for item in report["issues"]}, {"build", "hot"})

    def test_reject_malformed_tsv_or_matrix(self):
        data = benchmark(1)
        lines = data.splitlines(keepends=True)
        bad_inputs = [data.replace("\tphase", "\tPhase"), data + "\n", data + lines[1],
                      "".join(lines[:-1]), "".join(lines[:2] + lines[3:]), data.replace("\t1\t1\t", "\t1\t2\t"),
                      data.replace("20.000\t20.000", "20.000\t21.000"), data.replace("Measured\t\n", "Measured\n"),
                      benchmark(1, identity=TARGET.lower()), benchmark(1, phase="Hot"),
                      benchmark(1, status="NotRun"), benchmark(1, status="N/A"), benchmark(1, reason="skipped"),
                      benchmark(1, samples="10"), benchmark(1, iterations="999"), benchmark(1, samples="12"),
                      benchmark(1, samples="11.0"), benchmark(1, allocs_per_call=""), benchmark(1, p95_ns="50")]
        plan = gate.parse_plan(PLAN)
        for text in bad_inputs:
            with self.subTest(text=text), self.assertRaises(ValueError):
                gate.parse_run(plan, *pair(1, text))
        self.cli("freeze", [(b"\xff", pair(1)[1])] + baseline()[1:], 2)

    def test_invalid_numbers_never_convert_to_zero_or_infinity(self):
        plan = gate.parse_plan(PLAN)
        for bad in ["-0", "-1", "NaN", "inf", "+1", "1e999", "1e-999", "1,1", " 1", "N/A",
                    "0.0000000001", "00", "0x00", "１", "1" * 100]:
            for field in ["p50_ns", "p95_ns", "allocs_per_call", "bytes_copied_per_call"]:
                with self.subTest(field=field, bad=bad), self.assertRaises(ValueError):
                    gate.parse_run(plan, *pair(1, benchmark(1, **{field: bad})))
            with self.subTest(cost=bad), self.assertRaises(ValueError):
                gate.parse_run(plan, *pair(1, generate_full_ms=bad))

    def test_cost_receipt_requires_every_field_and_matching_raw_bytes(self):
        plan = gate.parse_plan(PLAN)
        for kwargs in [{k: ""} for k in gate.COST_TABLE if k != "reason"] + [
            {"status": "NotRun", "reason": "no build"}, {"identity": TARGET.lower()},
            {"run_id": "0" * 32}, {"package_bytes": "1.5"}, {"package_bytes": str(2**63)},
            {"captured_utc": "2024-02-30T00:00:00Z"}, {"compile_incremental_ms": "0"},
        ]:
            with self.subTest(kwargs=kwargs), self.assertRaises(ValueError):
                gate.parse_run(plan, *pair(1, **kwargs))
        text, cost = pair(1)
        for invalid in ["", cost + cost.splitlines(keepends=True)[1], pair(2)[1]]:
            with self.assertRaises(ValueError):
                gate.parse_run(plan, text, invalid)

    def test_builtin_matrix_gates_every_hot_scenario_including_non_small_peers(self):
        identity = ("machine=lab;ue=test;platform=Win64;arch=x86_64;configuration=Development;"
                    "target=Editor;project=Fixture;rust=ARurealBenchmarkActor;suite=2")

        def full(n, slow=False):
            records = [HEADER]
            for w in sorted(gate.SUITE2_WORKLOADS):
                for impl in sorted(gate.SUITE2_IMPLEMENTATIONS):
                    prefix = f"{identity}\t{w}\t{impl}\t"
                    records.append(prefix + "cold\t1\t1\t23\t23\t\t\tMeasured\t\n")
                    p95 = 101 if slow and (w, impl) == ("string_array_ref", "UnrealSharp") else 100
                    counter = "0" if w in gate.SMALL else ""
                    records.append(prefix + f"hot\t11\t1000\t{50 + n}\t{p95}\t{counter}\t\tMeasured\t\n")
            return pair(n, "".join(records), identity=identity)

        report = self.cli("freeze", [full(i) for i in range(1, 6)], identity=identity)
        self.assertEqual(len(report["metrics"]), 50 + 25 + 5)
        report = self.cli("check", [full(11), full(12, slow=True), full(13)], 1)
        self.assertEqual(len(report["issues"]), 1)
        self.assertEqual(report["issues"][0]["implementation"], "UnrealSharp")
        self.assertEqual(report["issues"][0]["workload"], "string_array_ref")

    def test_allocation_unavailable_reason_is_narrowly_scoped(self):
        row = {
            "status": "Measured",
            "allocs_per_call": "",
            "bytes_copied_per_call": "",
            "reason": gate.ALLOCATION_UNAVAILABLE,
        }
        gate.measured(row)
        row["reason"] = "some other reason"
        with self.assertRaises(ValueError):
            gate.measured(row)
        row["reason"] = gate.ALLOCATION_UNAVAILABLE
        row["allocs_per_call"] = "0"
        row["bytes_copied_per_call"] = "0"
        with self.assertRaises(ValueError):
            gate.measured(row)

    def test_reviewed_plan_and_current_suite_cannot_be_silently_reduced(self):
        identity = ("machine=lab;ue=test;platform=Win64;arch=x86_64;configuration=Development;"
                    "target=Editor;project=Fixture;rust=ARurealBenchmarkActor;suite=2")
        matrix = gate.suite2_plan(identity)
        plan = gate.parse_plan(matrix)
        self.assertEqual(len(plan.cases), 50)
        self.assertEqual(plan.cases["i32_mixed", "RustFastPath"], ("small", 11, 1000))
        self.assertEqual(plan.cases["matrix_identity", "Blueprint"], ("other", 11, 1000))
        with self.assertRaises(ValueError):
            gate.suite2_plan(TARGET)
        for bad in [PLAN.replace(TARGET, "N/A"), PLAN.replace("small", "other"),
                    PLAN.replace("11\t1000", "10\t1000"), PLAN + PLAN.splitlines(keepends=True)[1],
                    PLAN.replace(TARGET, TARGET.lower(), 1), matrix.replace("machine=lab", "machine="),
                    matrix.replace("noop\tRust\tsmall", "noop\tRust\tother"),
                    "\n".join(matrix.splitlines()[:-1])]:
            with self.subTest(bad=bad[:100]), self.assertRaises(ValueError):
                gate.parse_plan(bad)


if __name__ == "__main__":
    unittest.main()

"""Summarize three archived M6-01 benchmark rounds without touching source data."""
from __future__ import annotations

import csv
import hashlib
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[4] / "Saved/Evidence/M601"
ROUNDS = [1, 2, 3]
LOGS = {
    1: Path("D:/UnrealProjects/RurealExample/Saved/Logs/RurealBenchmarkRound1.log"),
    2: Path("D:/UnrealProjects/RurealExample/Saved/Logs/RurealBenchmarkRound2.log"),
    3: Path("D:/UnrealProjects/RurealExample/Saved/Logs/RurealBenchmarkRound3.log"),
}
RANGE = re.compile(r"range\s+([0-9.]+)[–-]([0-9.]+)")


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def hot_markdown_rows(path: Path) -> list[list[str]]:
    lines = path.read_text(encoding="utf-8").splitlines()
    start = next(i for i, line in enumerate(lines) if line.startswith("## Hot dispatch"))
    rows: list[list[str]] = []
    for line in lines[start + 1:]:
        if line.startswith("## "):
            break
        if not line.startswith("|"):
            continue
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if len(cells) != 6 or cells[0] in {"Scenario", "---"} or set(cells[0]) <= {"-", ":"}:
            continue
        rows.append(cells)
    return rows


result: dict = {"rounds": [], "hot": {}, "cold": {}}
identity = None
for number in ROUNDS:
    directory = ROOT / f"R{number}"
    tsv_path = directory / "Benchmark.tsv"
    md_path = directory / "Benchmark.md"
    with tsv_path.open(encoding="utf-8", newline="") as stream:
        rows = list(csv.DictReader(stream, delimiter="\t"))
    identities = {row["identity"] for row in rows}
    if len(identities) != 1:
        raise SystemExit(f"mixed identity in round {number}")
    current = identities.pop()
    if identity is None:
        identity = current
    elif current != identity:
        raise SystemExit(f"identity changed in round {number}")
    hot = [row for row in rows if row["phase"] == "hot"]
    cold = [row for row in rows if row["phase"] == "cold"]
    markdown = hot_markdown_rows(md_path)
    if len(markdown) != len(hot):
        raise SystemExit(f"hot row count differs in round {number}: {len(hot)} vs {len(markdown)}")
    for row, md in zip(hot, markdown):
        match = RANGE.search(md[5])
        item = result["hot"].setdefault(f"{row['workload']}/{row['implementation']}", {})
        item[str(number)] = {
            "p50_ns": float(row["p50_ns"]) if row["p50_ns"] else None,
            "p95_ns": float(row["p95_ns"]) if row["p95_ns"] else None,
            "sample_range_ns": [float(match.group(1)), float(match.group(2))] if match else None,
            "status": row["status"],
        }
    for row in cold:
        item = result["cold"].setdefault(f"{row['workload']}/{row['implementation']}", {})
        item[str(number)] = {
            "p50_ns": float(row["p50_ns"]) if row["p50_ns"] else None,
            "p95_ns": float(row["p95_ns"]) if row["p95_ns"] else None,
            "status": row["status"],
        }
    result["rounds"].append({
        "round": number,
        "log": str(LOGS[number]),
        "log_sha256": sha(LOGS[number]),
        "tsv_sha256": sha(tsv_path),
        "md_sha256": sha(md_path),
    })

for key, values in result["hot"].items():
    measured = [value for value in values.values() if value["status"] == "Measured"]
    if measured:
        values["combined"] = {
            "p50_ns": [min(value["p50_ns"] for value in measured), max(value["p50_ns"] for value in measured)],
            "p95_ns": [min(value["p95_ns"] for value in measured), max(value["p95_ns"] for value in measured)],
            "sample_range_ns": [
                min(value["sample_range_ns"][0] for value in measured if value["sample_range_ns"]),
                max(value["sample_range_ns"][1] for value in measured if value["sample_range_ns"]),
            ] if all(value["sample_range_ns"] for value in measured) else None,
        }
for key, values in result["cold"].items():
    measured = [value for value in values.values() if value["status"] == "Measured"]
    if measured:
        values["combined"] = {
            "p50_ns": [min(value["p50_ns"] for value in measured), max(value["p50_ns"] for value in measured)],
            "p95_ns": [min(value["p95_ns"] for value in measured), max(value["p95_ns"] for value in measured)],
        }

result["identity"] = identity
result["allocation_columns"] = "blank with per-row unavailable reason"
(ROOT / "Rounds.json").write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

lines = [
    "# M6-01 Benchmark Rounds",
    "",
    f"- identity: `{identity}`",
    "- Rounds: 3 sequential runs, 11 samples x 1000 hot iterations; cold remains 1 sample per run.",
    "- Allocation/copy columns remain blank with the per-row unavailable reason; no inference.",
    "",
    "| Workload/Implementation | R1 P50/P95 | R2 P50/P95 | R3 P50/P95 | Combined P50/P95 | Hot sample range |",
    "|---|---:|---:|---:|---:|---:|",
]
for key in sorted(result["hot"]):
    values = result["hot"][key]
    cells = []
    for number in ROUNDS:
        value = values.get(str(number))
        cells.append(f"{value['p50_ns']:.1f}/{value['p95_ns']:.1f}" if value and value["p50_ns"] is not None else "N/A")
    combined = values.get("combined")
    combined_text = f"{combined['p50_ns'][0]:.1f}-{combined['p50_ns'][1]:.1f}/{combined['p95_ns'][0]:.1f}-{combined['p95_ns'][1]:.1f}" if combined else "N/A"
    sample = combined["sample_range_ns"] if combined else None
    sample_text = f"{sample[0]:.1f}-{sample[1]:.1f}" if sample else "N/A"
    lines.append(f"| {key} | {cells[0]} | {cells[1]} | {cells[2]} | {combined_text} | {sample_text} |")
(ROOT / "Rounds.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
print(ROOT / "Rounds.json")
print(ROOT / "Rounds.md")

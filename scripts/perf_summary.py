#!/usr/bin/env python3
"""把 `scripts/perf.sh` 收集到的 `PERF {json}` 行汇总成一份基线 JSON。

用法：python3 scripts/perf_summary.py <raw.txt> [--runs N] [--label 说明]

- 输入：每行形如 `PERF {"app":"reader","phase":"cold_start","page_ready_ms":…}`（stdout 原样）。
- 输出：stdout 一份 JSON（同一个 (app, phase, 字段) 跨多次运行取中位数与 p95），
  同时打印一张人读的表。机器信息由调用方通过 --machine 传入（shell 里采集）。
"""

import json
import statistics
import sys


def percentile(values: list[float], fraction: float) -> float:
    ordered = sorted(values)
    index = round((len(ordered) - 1) * fraction)
    return ordered[index]


def parse_args(argv: list[str]) -> tuple[str, list[tuple[str, str]], str]:
    if not argv:
        raise SystemExit(__doc__)
    path = argv[0]
    machine: list[tuple[str, str]] = []
    label = ""
    index = 1
    while index < len(argv):
        flag = argv[index]
        value = argv[index + 1]
        if flag == "--machine":
            key, _, text = value.partition("=")
            machine.append((key, text))
        elif flag == "--label":
            label = value
        else:
            raise SystemExit(f"未知参数：{flag}")
        index += 2
    return path, machine, label


def main() -> None:
    path, machine, label = parse_args(sys.argv[1:])
    samples: dict[tuple[str, str], dict[str, list[float]]] = {}
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if not line.startswith("PERF "):
                continue
            record = json.loads(line[len("PERF ") :])
            app = record.pop("app")
            phase = record.pop("phase")
            bucket = samples.setdefault((app, phase), {})
            for key, value in record.items():
                bucket.setdefault(key, []).append(float(value))

    metrics: dict[str, dict[str, dict[str, dict[str, float]]]] = {}
    for (app, phase), fields in sorted(samples.items()):
        app_metrics = metrics.setdefault(app, {})
        phase_metrics: dict[str, dict[str, float]] = {}
        for key, values in sorted(fields.items()):
            phase_metrics[key] = {
                "median": round(statistics.median(values), 2),
                "p95": round(percentile(values, 0.95), 2),
                "min": round(min(values), 2),
                "max": round(max(values), 2),
                "runs": len(values),
            }
        app_metrics[phase] = phase_metrics

    report = {
        "label": label,
        "machine": dict(machine),
        "metrics": metrics,
    }
    print(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True))

    print("\n=== 汇总（中位数，括号里是本轮最小/最大） ===", file=sys.stderr)
    for app, phases in sorted(metrics.items()):
        for phase, fields in sorted(phases.items()):
            parts = [
                f"{key}={value['median']} ({value['min']}~{value['max']})"
                for key, value in sorted(fields.items())
            ]
            print(f"{app:8s} {phase:16s} " + "  ".join(parts), file=sys.stderr)


if __name__ == "__main__":
    main()

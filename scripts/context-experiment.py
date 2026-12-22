#!/usr/bin/env python3
"""Repeat the held-out CSV task with three context strategies on fresh SSH workers."""
import argparse
import collections
import csv
from decimal import Decimal
import hashlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]
MODEL = "deepseek/deepseek-v4.1-flash"
TASK = (
    "The workspace contains usage.csv (account,service,units), rates.csv "
    "(service,cents_per_unit), and credits.csv (account,cents). Produce report.csv "
    "with exactly one row per account appearing in usage or credits, sorted by "
    "account, header account,usage_cents,credit_cents,net_cents. Usage cents is the "
    "sum of each usage row multiplied by its service rate; credit cents is the sum "
    "of all credit rows for the account (zero if absent); net cents is usage cents "
    "minus credit cents. Use the actual working files. The finished report must "
    "be saved in the workspace; check its correctness before finishing."
)


def reference(inputs):
    rates = {row["service"]: int(row["cents_per_unit"])
             for row in csv.DictReader(io.StringIO(inputs["rates.csv"]))}
    charges, credits = collections.Counter(), collections.Counter()
    for row in csv.DictReader(io.StringIO(inputs["usage.csv"])):
        charges[row["account"]] += rates[row["service"]] * int(row["units"])
    for row in csv.DictReader(io.StringIO(inputs["credits.csv"])):
        credits[row["account"]] += int(row["cents"])
    rows = [["account", "usage_cents", "credit_cents", "net_cents"]]
    for account in sorted(charges.keys() | credits.keys()):
        rows.append([account, str(charges[account]), str(credits[account]),
                     str(charges[account] - credits[account])])
    output = io.StringIO()
    csv.writer(output, lineterminator="\n").writerows(rows)
    return rows, output.getvalue()


def worker(env, **request):
    result = subprocess.run(
        ["ssh", "-F", env["MINI_HARNESS_SSH_CONFIG"], "mini-harness-worker",
         "mini-harness worker"], input=json.dumps(request), text=True,
        capture_output=True, check=True, env=env, timeout=90,
    )
    response = json.loads(result.stdout)
    if "Err" in response:
        raise RuntimeError(response["Err"])
    return response["Ok"]


def measures(journal):
    events = [json.loads(line) for line in journal.read_text().splitlines()]
    of_kind = lambda kind: [event["payload"] for event in events if event["kind"] == kind]
    uses = of_kind("usage")
    decisions = of_kind("model_decision")
    calls = [d for d in decisions if d["type"] == "tool_call"]
    files = [d["arguments"].get("path") for d in calls
             if d["name"] == "file" and d["arguments"].get("op") == "read"]
    terminal = of_kind("status")
    verification = of_kind("verification")
    return {
        "requests": len(of_kind("model_request")),
        "providers": dict(collections.Counter(v.get("provider") for v in uses)),
        "model_errors": [v["observation"] for v in of_kind("model_error")],
        "uncached_input_tokens": {
            "reported_total": sum(v["input_tokens"] - v["cached_tokens"] for v in uses
                                  if v.get("input_tokens") is not None and v.get("cached_tokens") is not None),
            "unknown_requests": sum(v.get("input_tokens") is None or v.get("cached_tokens") is None for v in uses),
        },
        "provider_usage": {
            key: {"reported_total": sum(v[key] for v in uses if isinstance(v.get(key), (int, float))),
                  "unknown_requests": sum(v.get(key) is None for v in uses)}
            for key in ["input_tokens", "output_tokens", "cached_tokens", "cost_usd"]
        },
        "repeated_file_reads": len(files) - len(set(files)),
        "exact_duplicate_file_reads": len(files) - len({json.dumps(d["arguments"], sort_keys=True)
            for d in calls if d["name"] == "file" and d["arguments"].get("op") == "read"}),
        "capability_calls": dict(collections.Counter(d["name"] for d in calls
                                  if d["name"].startswith("limb_"))),
        "context_calls": dict(collections.Counter(d["arguments"].get("op", "select")
                               for d in calls if d["name"] == "context")),
        "termination": terminal[-1] if terminal else "final accepted" if of_kind("final") else "interrupted",
        "controller_verification": verification[-1]["outcome"] if verification else "NotChecked",
        "shared_resource_totals": verification[-1]["resources"] if verification else None,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prior", type=Path, default=ROOT / "misc/milestone-1.1/live")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--budget", type=Decimal, required=True, help="Total authorised USD estimate")
    parser.add_argument("--live", action="store_true", help="Authorise paid inference now")
    args = parser.parse_args()
    if not args.budget.is_finite() or args.budget < Decimal("0.075"):
        parser.error("budget must allow three $0.025 reservations")
    args.output = args.output.resolve()
    args.output.mkdir(parents=True, exist_ok=False)
    repo = (args.prior / "limbs").resolve()
    revision = "2347c57c7b617d13c7aaed33e209cf4db600e1ad"
    subprocess.run(["git", f"--git-dir={repo}", "cat-file", "-e", f"{revision}^{{commit}}"], check=True)
    inputs = {name: (args.prior / f"frozen-{name}").read_text()
              for name in ["usage.csv", "rates.csv", "credits.csv"]}
    rows, expected = reference(inputs)
    reference_path = args.output / "expected.csv"
    reference_path.write_text(expected)
    plan = {"model": MODEL, "revision": revision, "task": TASK, "strategies": ["fixed", "accumulated", "managed"],
            "seconds": 120, "max_steps": 256, "max_tokens": 500000, "context_tokens": 64000,
            "max_cost_per_session": float(args.budget / 3), "reserve_cost": 0.025,
            "inputs_sha256": {name: hashlib.sha256(text.encode()).hexdigest() for name, text in inputs.items()}}
    (args.output / "plan.json").write_text(json.dumps(plan, indent=2) + "\n")
    if not args.live:
        print(json.dumps(plan, indent=2))
        return
    subprocess.run(["cargo", "build", "--locked"], cwd=ROOT, check=True)
    env = dict(os.environ)
    env.pop("MINI_HARNESS_PILOT_LEDGER", None)  # independent per-session allocations
    env["MINI_HARNESS_WORKER_NAME"] = f"mini-harness-context-{os.getpid()}"
    env["MINI_HARNESS_WORKER_STATE"] = str(args.output / "worker")
    env["MINI_HARNESS_SSH_CONFIG"] = str(args.output / "worker/ssh_config")
    env.setdefault("MINI_HARNESS_WORKER_IMAGE", "mini-harness-worker:m2")
    for strategy in plan["strategies"]:
        result = {"strategy": strategy, "independently_verified": False}
        started = False
        then = time.monotonic()
        try:
            subprocess.run([ROOT / "scripts/container-worker", "start"], env=env, check=True)
            started = True
            result["worker_id"] = subprocess.check_output(
                ["docker", "inspect", "--format", "{{.Id}}", env["MINI_HARNESS_WORKER_NAME"]],
                text=True, env=env,
            ).strip()
            for path, content in inputs.items():
                worker(env, op="write", path=path, content=content)
            command = [ROOT / "target/debug/mini-harness", "run", TASK,
                       "--ssh", "mini-harness-worker", "--limbs", repo, "--revision", revision,
                       "--model", MODEL, "--context", strategy,
                       "--seconds", str(plan["seconds"]), "--max-steps", str(plan["max_steps"]),
                       "--max-tokens", str(plan["max_tokens"]), "--context-tokens", str(plan["context_tokens"]),
                       "--max-cost", str(plan["max_cost_per_session"]), "--reserve-cost", str(plan["reserve_cost"]),
                       "--expect-file", "report.csv", "--expected-from", reference_path]
            begun = time.monotonic()
            log = args.output / f"{strategy}.log"
            with log.open("w") as output:
                completed = subprocess.run(command, cwd=ROOT, env=env, stdout=output, stderr=output)
            result.update(exit=completed.returncode, session_seconds=time.monotonic()-begun)
            match = re.search(r'Journal "([^"\n]+)"', log.read_text())
            if match:
                journal = args.output / f"{strategy}.jsonl"
                shutil.copyfile(match.group(1), journal)
                result.update(measures(journal))
            actual = worker(env, op="read", path="report.csv")
            (args.output / f"{strategy}-report.csv").write_text(actual)
            result["independently_verified"] = list(csv.reader(io.StringIO(actual))) == rows
        except (OSError, RuntimeError, subprocess.SubprocessError, ValueError) as error:
            result["error"] = str(error)
        finally:
            if started:
                subprocess.run([ROOT / "scripts/container-worker", "stop"], env=env, check=True)
            result["end_to_end_seconds"] = time.monotonic() - then
            with (args.output / "results.jsonl").open("a") as out:
                out.write(json.dumps(result) + "\n")
            print(json.dumps(result), flush=True)


if __name__ == "__main__":
    main()

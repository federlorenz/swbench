"""Time the app's work on simulated air-quality logs of 1 to 100 million rows.

    cargo build --locked --release -p swbench
    cargo build --locked --release --example scale_bench
    python3 examples/scale_bench.py FOLDER [ROWS_IN_MILLIONS ...]

Each operation runs in a process of its own, so that its memory is its own,
and is stopped after 15 minutes or above a share of the computer's memory.
Results go to FOLDER/results.csv, one line each, as they come. 100 million
rows need about 25 GB of disk, most of it for the CSV export. Peak memory is
measured on Linux only.
"""

import csv
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROWS = 100_000
SECONDS = 15 * 60
SUFFIX = ".exe" if os.name == "nt" else ""
RELEASE = Path(__file__).resolve().parent.parent / "target" / "release"
APP = RELEASE / f"swbench{SUFFIX}"
BENCH = RELEASE / "examples" / f"scale_bench{SUFFIX}"
COLUMNS = (
    "million_rows operation outcome open_s work_s draw_s first_page_s page_s "
    "slowest_page_s opened_mb peak_mb rows_out file_mb"
).split()


def memory_limit_mb():
    try:
        with open("/proc/meminfo") as file:
            return int(file.readline().split()[1]) // 1024 * 80 // 100
    except OSError:
        return None


def peak_mb(pid):
    try:
        with open(f"/proc/{pid}/status") as file:
            for line in file:
                if line.startswith("VmHWM:"):
                    return int(line.split()[1]) // 1024
    except OSError:
        pass
    return 0


def run(*command):
    """Its output, how it ended, its seconds and its peak memory."""
    started = time.perf_counter()
    limit = memory_limit_mb()
    process = subprocess.Popen(
        [str(part) for part in command],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    peak, outcome = 0, "ok"
    while True:
        try:
            out, err = process.communicate(timeout=0.1)
            break
        except subprocess.TimeoutExpired:
            peak = max(peak, peak_mb(process.pid))
            if outcome == "ok" and time.perf_counter() - started > SECONDS:
                outcome = "too slow"
                process.kill()
            elif outcome == "ok" and limit and peak > limit:
                outcome = "too much memory"
                process.kill()
    seconds = round(time.perf_counter() - started, 2)
    if outcome == "ok" and process.returncode:
        outcome = "failed: " + (err.strip().splitlines() or ["no message"])[-1]
    return out, outcome, seconds, peak or None


def main():
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    folder = Path(sys.argv[1]).resolve()
    sizes = sorted(int(size) for size in sys.argv[2:]) or [1, 10, 50, 100]
    folder.mkdir(parents=True, exist_ok=True)
    operations = run(BENCH, "list")[0].split()
    results = folder / "results.csv"
    if not results.exists():
        results.write_text(",".join(COLUMNS) + "\n")

    def record(size, operation, outcome, **values):
        row = dict(million_rows=size, operation=operation, outcome=outcome, **values)
        with open(results, "a", newline="") as file:
            csv.DictWriter(file, COLUMNS, extrasaction="ignore").writerow(row)
        print({name: value for name, value in row.items() if value is not None}, flush=True)

    with open(results) as file:
        done = {(int(row["million_rows"]), row["operation"]) for row in csv.DictReader(file)}
    for size in sizes:
        _, outcome, seconds, _ = run(BENCH, "generate", folder, size * 1_000_000 // ROWS, ROWS)
        print(f"{size} million rows written: {outcome}, {seconds} s", flush=True)

        def dataset(name, logs, save):
            """Scan the logs and save them as a .swb file."""
            cache, document = folder / f"cache-{name}", folder / f"{name}.json"
            shutil.rmtree(cache, ignore_errors=True)
            _, outcome, seconds, peak = run(
                APP, "scan", folder / logs, folder / save, cache, document
            )
            if logs == "logs":
                read = sum(path.stat().st_size for path in (folder / logs).rglob("*.csv"))
                record(size, "scan", outcome, work_s=seconds, peak_mb=peak, file_mb=read // 10**6)
            file = folder / f"{name}.swb"
            file.unlink(missing_ok=True)
            _, outcome, seconds, peak = run(APP, "save-dataset", document, file)
            if logs == "logs":
                saved = file.stat().st_size // 10**6 if file.exists() else None
                record(size, "save", outcome, work_s=seconds, peak_mb=peak, file_mb=saved)
            shutil.rmtree(cache, ignore_errors=True)
            return file

        air, homes = folder / f"air-{size}.swb", folder / f"homes-{size}.swb"
        if not air.exists():
            dataset(f"homes-{size}", "homes", "homes.toml")
            dataset(f"air-{size}", "logs", "air.toml")
        for operation in operations:
            if (size, operation) in done:
                continue
            out, outcome, _, peak = run(BENCH, "run", air, homes, operation, folder)
            values = json.loads(out.splitlines()[-1]) if outcome == "ok" else {}
            record(size, operation, outcome, **({"peak_mb": peak} | values))


if __name__ == "__main__":
    main()

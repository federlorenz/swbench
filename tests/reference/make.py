"""The readings and the expected statistics that tests/statistics.rs checks.

Everything is worked out here from the readings with NumPy, SciPy and pandas,
following the rules in the reference and using none of the app's code:

    python make.py

needs numpy, scipy and pandas. The readings are seeded, so another run gives
the same files.
"""

import json
from pathlib import Path

import numpy as np
import pandas as pd
from scipy import stats

HERE = Path(__file__).resolve().parent
RNG = np.random.default_rng(20261228)
ZONE = "Europe/London"
THRESHOLD = 25.0
MINUTE = 60_000
# The windows checked, in minutes.
WINDOWS = [30, 60, 480, 1440]


def ms(times):
    return pd.DatetimeIndex(times).tz_localize(None).as_unit("ms").asi8


def readings():
    """Each monitor's readings: (UTC milliseconds, values)."""

    def lognormal(n):
        return np.round(RNG.lognormal(3.0, 0.9, n), 3)

    def times(start, seconds):
        return ms([start])[0] + np.asarray(seconds, "int64") * 1000

    logs = {}
    # Every 10 minutes across the hour the clocks go back in.
    logs["autumn"] = times("2026-10-24 12:00", np.arange(200) * 600)
    # Every 10 minutes across the hour they skip, ending within that day.
    logs["spring"] = times("2026-03-28 00:00", np.arange(180) * 600)
    # Unevenly spaced, with long gaps, across the skipped hour.
    steps = RNG.integers(20, 1200, 220)
    steps[[40, 90, 91, 150]] = [9000, 14_000, 7000, 11_000]
    logs["irregular"] = times("2026-03-28 10:00:10", np.cumsum(steps))
    # Turns of one and two minutes.
    logs["uneven"] = times("2026-06-01 00:00", np.cumsum(np.tile([60, 120], 50)))
    # One reading in each window.
    logs["hourly"] = times("2026-06-01 00:00", np.arange(24) * 3600)
    # Four hours missing, and as many readings written twice.
    kept = np.setdiff1d(np.arange(288), np.arange(120, 168))
    logs["repeated"] = times("2026-06-01 00:00", np.r_[kept, kept[:48]] * 300)
    # A single reading: no interval is known.
    logs["single"] = times("2026-06-01 09:00", [0])
    logs = {name: (time, lognormal(len(time))) for name, time in logs.items()}
    # Two readings above any other, and some missing ones.
    logs["autumn"][1][[7, 8]] = [900.0, 1200.0]
    logs["autumn"][1][[30, 31, 32, 60]] = np.nan
    return logs


def wall(utc, basis):
    """The times as the monitor's clock shows them."""
    if basis == "utc":
        return np.asarray(utc)
    times = pd.DatetimeIndex(np.asarray(utc, "datetime64[ms]")).tz_localize("UTC")
    return times.tz_convert(ZONE).tz_localize(None).as_unit("ms").asi8


def windows(utc, width, basis):
    """Each time's window, and which pass of it: the clock shows 01:00 to
    02:00 twice on 25 October."""
    shown = wall(utc, basis)
    start = shown // width * width
    if basis == "utc":
        return start, np.zeros(len(start), int)
    fold = ms(["2026-10-25 01:00"])[0]
    inside = (start >= fold) & (start + width <= fold + 60 * MINUTE)
    return start, (inside & (shown == utc)).astype(int)


def usual(times):
    """The usual interval between readings: the median, in whole ms."""
    gaps = np.diff(np.unique(times))
    return int(np.median(gaps)) if len(gaps) else None


def expected_readings(first, end, width, basis, cadence):
    """How many readings each window should have, counting its half seconds
    between the first reading and one interval past the last."""
    grid = np.arange(first, end, 500)
    keys = pd.MultiIndex.from_arrays(windows(grid, width, basis))
    size = pd.Series(1, index=keys).groupby(level=[0, 1]).sum()
    return (size * 500 / cadence).round().clip(lower=1)


def weights(times, cadence):
    """The time each reading stands for, in ms; None when unknown."""
    gaps = np.diff(times)
    positive = gaps[gaps > 0]
    middle = int(np.median(positive)) if len(positive) else cadence
    if middle is None:
        return None
    return np.r_[np.where(gaps > 2 * middle, middle, gaps), middle].astype(float)


def summary(times, values, cadence, expected):
    n = len(values)
    if n == 0:
        return dict(count=0, sum=0, completeness=0 if expected else None)
    mean = values.mean()
    row = dict(count=n, sum=values.sum(), mean=mean, min=values.min(), max=values.max())
    row["q1"], row["median"], row["q3"] = np.percentile(values, [25, 50, 75])
    if n > 1:
        row["std"] = values.std(ddof=1)
        row["se"] = stats.sem(values)
        row["ci_low"], row["ci_high"] = stats.t.interval(0.95, n - 1, mean, row["se"])
    held = weights(times, cadence)
    even = np.ones(n) if held is None else held
    row["twmean"] = np.average(values, weights=even)
    row["pct_above"] = 100 * even[values > THRESHOLD].sum() / even.sum()
    if held is not None:
        row["time_above_ms"] = held[values > THRESHOLD].sum()
    if expected:
        row["completeness"] = min(100.0, 100 * len(np.unique(times)) / expected)
    return row


def table(logs):
    rows, coverage = [], []
    for name, (times, values) in logs.items():
        order = np.argsort(times, kind="stable")
        times, values = times[order], values[order]
        first, last = times[0], times[-1]
        # A window whose readings are all missing has a row too.
        logged = times
        known = ~np.isnan(values)
        times, values = times[known], values[known]
        cadence = usual(times)
        end = last + (cadence or 0)
        whole = max(1, round((end - first) / cadence)) if cadence else None
        rows.append(
            dict(monitor=name, basis="utc", minutes=0, start=0, second_pass=0)
            | summary(times, values, cadence, whole)
        )
        for basis in ("utc", "local"):
            for minutes in WINDOWS:
                width = minutes * MINUTE
                start, second = windows(times, width, basis)
                expected = (
                    expected_readings(first, end, width, basis, cadence)
                    if cadence
                    else None
                )
                shown = zip(*(part.tolist() for part in windows(logged, width, basis)))
                for key in sorted(set(shown)):
                    here = (start == key[0]) & (second == key[1])
                    rows.append(
                        dict(monitor=name, basis=basis, minutes=minutes)
                        | dict(start=key[0], second_pass=key[1])
                        | summary(
                            times[here],
                            values[here],
                            cadence,
                            None if expected is None else expected[key],
                        )
                    )
                if expected is None or basis == "utc" or minutes < 60:
                    continue
                # The Coverages View shows both passes of a window as one.
                for window, size in expected.groupby(level=0).sum().items():
                    here = len(np.unique(times[start == window]))
                    coverage.append(
                        dict(monitor=name, minutes=minutes, start=window)
                        | dict(readings=here, expected=int(size))
                        | dict(percent=min(100.0, 100 * here / size))
                    )
    return pd.DataFrame(rows), pd.DataFrame(coverage)


def plots():
    """Fits, agreement, boxes and error bars of small and large samples."""
    x = np.round(RNG.lognormal(3.0, 0.6, 60), 3)
    y = np.round(1.2 * x + 4 + RNG.normal(0, 5, 60), 3)
    line = stats.linregress(x, y)
    slope = (x @ y) / (x @ x)
    gap = y - x
    fits = dict(
        slope=line.slope,
        intercept=line.intercept,
        r_squared=line.rvalue**2,
        slope_through_zero=slope,
        r_squared_through_zero=1 - ((y - slope * x) ** 2).sum() / (y @ y),
        bias=gap.mean(),
        sd=gap.std(ddof=1),
        limits=[gap.mean() - 1.96 * gap.std(ddof=1), gap.mean() + 1.96 * gap.std(ddof=1)],
        mae=np.abs(gap).mean(),
        rmse=np.sqrt((gap**2).mean()),
    )
    samples = []
    for n in (2, 3, 5, 10, 30, 200):
        values = np.round(RNG.lognormal(3.0, 0.9, n), 3)
        q1, median, q3 = np.percentile(values, [25, 50, 75])
        near = values[(values >= q1 - 1.5 * (q3 - q1)) & (values <= q3 + 1.5 * (q3 - q1))]
        se = stats.sem(values)
        samples.append(
            dict(
                values=values.tolist(),
                q1=q1,
                median=median,
                q3=q3,
                low_whisker=min(near.min(), q1),
                high_whisker=max(near.max(), q3),
                sd=values.std(ddof=1),
                se=se,
                ci95=stats.t.ppf(0.975, n - 1) * se,
            )
        )
    return dict(x=x.tolist(), y=y.tolist(), fits=fits, samples=samples)


def main():
    logs = readings()
    folder = HERE / "logs" / "site"
    folder.mkdir(parents=True, exist_ok=True)
    for name, (times, values) in logs.items():
        stamps = pd.DatetimeIndex(times.astype("datetime64[ms]"))
        lines = ["timestamp,pm"]
        for stamp, value in zip(stamps.strftime("%Y-%m-%dT%H:%M:%SZ"), values):
            lines.append(f"{stamp},{'NA' if np.isnan(value) else value}")
        write(folder / f"{name}.csv", "\n".join(lines) + "\n")
    rows, coverage = table(logs)
    write(HERE / "table.csv", rows.to_csv(index=False, lineterminator="\n", float_format="%.13g"))
    write(HERE / "coverage.csv", coverage.to_csv(index=False, lineterminator="\n", float_format="%.13g"))
    write(HERE / "plots.json", json.dumps(plots(), indent=1, default=float) + "\n")


def write(path, text):
    path.write_text(text, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()

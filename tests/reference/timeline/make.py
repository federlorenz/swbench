"""How long each household's stoves stayed in each state, worked out minute by
minute in NumPy, for src/render/reference_timeline.rs to compare.

Run `python make.py` here to write readings.csv and timelines.json again; it
needs numpy and pandas. The readings are made up: loggers on stoves in two
arms, with silences, blank states, two loggers in some households, and one
that sometimes says two things at once.
"""

import json
from pathlib import Path

import numpy as np
import pandas as pd

HERE = Path(__file__).parent
rng = np.random.default_rng(20261230)
START = pd.Timestamp("2026-03-02 05:00")

rows = []
for household, arm, loggers, start, step in [
    ("H1", "LPG", ["a"], 0, 5),
    ("H2", "LPG", ["b", "c"], 600, 5),
    ("H3", "Control", ["d", "e"], 200, 10),
    ("H4", "Control", ["f"], 300, 1),
]:
    for index, logger in enumerate(loggers):
        minutes = np.arange(start + 45 * index, start + 45 * index + 2400, step)
        cooking = np.zeros(len(minutes), bool)
        for meal in rng.integers(0, 2400, 8):
            cooking |= abs(minutes - start - meal) < rng.integers(5, 60)
        state = np.where(cooking, "cooking", "idle").astype(object)
        state[rng.random(len(minutes)) < 0.02] = None
        kept = rng.random(len(minutes)) > 0.03
        for silence in rng.integers(0, 2400, 3):
            kept &= ~((minutes - start > silence) & (minutes - start < silence + rng.integers(20, 200)))
        for minute, value in zip(minutes[kept], state[kept]):
            rows.append((minute, household, arm, logger, value))
            if logger == "a" and rng.random() < 0.03:
                rows.append((minute, household, arm, logger, "lit"))
table = pd.DataFrame(rows, columns=["minute", "household", "arm", "logger", "state"])
table = table.sample(frac=1, random_state=1)
times = START + pd.to_timedelta(table["minute"], unit="min")
table.assign(time=times.dt.strftime("%Y-%m-%d %H:%M:%S"))[
    ["time", "household", "arm", "logger", "state"]
].to_csv(HERE / "readings.csv", index=False)

END = int(table["minute"].max()) + 2000


def minute_by_minute(readings, usual, gap):
    """The states a source has in each minute, and whether it is recording."""
    at = [set() for _ in range(END)]
    moments = np.sort(readings["minute"].unique())
    last = 0
    for moment in moments:
        said = readings.loc[readings["minute"] == moment, "state"].dropna()
        later = moments[moments > moment]
        lasts = later[0] - moment if len(later) and later[0] - moment <= gap else min(usual, gap)
        for minute in range(moment, moment + int(lasts)):
            at[minute] |= set(said)
        last = moment + int(lasts)
    recording = np.zeros(END, bool)
    recording[moments[0] : last] = True
    return at, recording


timelines = []
for by, panel, told_apart, gap in [
    (["household"], None, True, None),
    (["household"], "arm", True, 30),
    (["household"], None, False, None),
    (["arm"], None, True, 12),
    (["arm", "household"], None, True, 4),
    (["household", "logger"], None, True, None),
    ([], None, True, 60),
]:
    each, told = {}, {"known": 0, "several": 0, "partly": 0}
    gaps, days = [], {}
    keys = by + ([panel] if panel else [])
    groups = table.groupby(keys) if keys else [((), table)]
    for key, of_row in groups:
        row = " · ".join(key[: len(by)])
        sources = [part for _, part in of_row.groupby("logger")] if told_apart else [of_row]
        recorded = []
        for source in sources:
            waits = np.diff(np.sort(source["minute"].unique()))
            usual = float(np.median(waits))
            assert usual == int(usual)
            gaps.append(gap or 2 * int(usual))
            recorded.append(minute_by_minute(source, usual, gaps[-1]))
        stretches = []
        for minute in range(END):
            states = set().union(*(at[minute] for at, _ in recorded))
            if not states:
                continue
            state = states.pop() if len(states) == 1 else "More than one state"
            whole = all(bool(at[minute]) or not on[minute] for at, on in recorded)
            told["known"] += 1
            told["several"] += state == "More than one state"
            told["partly"] += not whole
            day = str((START + pd.Timedelta(minutes=minute)).date())
            named = f"{row} · {day}" if row else day
            hours = days.setdefault(named, {})
            hours[state] = hours.get(state, 0) + 1
            if stretches and stretches[-1][1:] == [minute, state, whole]:
                stretches[-1][1] += 1
            else:
                stretches.append([minute, minute + 1, state, whole])
        each[row] = stretches
    timelines.append(
        {
            "rows": by,
            "panel": panel,
            "told_apart": told_apart,
            "gap": gap,
            "gaps": [min(gaps), max(gaps)],
            "blank": int(table["state"].isna().sum()),
            **told,
            "stretches": each,
            "days": days,
        }
    )
(HERE / "timelines.json").write_text(json.dumps(timelines) + "\n")
print(len(table), "readings;", [(t["rows"], sum(map(len, t["stretches"].values())), t["known"], t["several"], t["partly"]) for t in timelines])

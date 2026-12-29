"""The readings, tables and expected values that tests/linked_statistics.rs
and src/render/reference_marks.rs check: calculated columns, matched readings,
links between datasets, and what each type of plot draws.

Everything is worked out here from the readings with NumPy, SciPy and pandas,
row by row, following the rules in the reference and using none of the app's
code:

    python make.py

needs numpy, scipy, pandas and matplotlib. The readings are seeded, so another run gives
the same files.
"""

import csv
import io
import json
import math
from pathlib import Path

import numpy as np
import pandas as pd
from matplotlib import cbook
from scipy import stats

HERE = Path(__file__).resolve().parent
RNG = np.random.default_rng(20261229)
ZONE = "Europe/London"
MINUTE = 60_000
NAN = float("nan")


def utc(text, zone="UTC"):
    """A clock time as milliseconds since 1970."""
    return pd.Timestamp(text, tz=zone).tz_convert("UTC").value // 10**6


def shown(ms):
    """An instant as London's clocks show it, in milliseconds."""
    return pd.Timestamp(int(ms), unit="ms", tz="UTC").tz_convert(ZONE).tz_localize(None).value // 10**6


def blank(value):
    return (
        value is None
        or (isinstance(value, float) and math.isnan(value))
        or (isinstance(value, str) and value.strip() == "")
    )


def write(path, columns, rows, head=()):
    out = io.StringIO()
    out.writelines(line + "\n" for line in head)
    writer = csv.writer(out, lineterminator="\n")
    writer.writerow(columns)
    writer.writerows([["NA" if blank(v) and not isinstance(v, str) else v for v in row] for row in rows])
    path = HERE / path
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(out.getvalue(), newline="\n")


# ---------------------------------------------------------------- the data


def monitor(name, start, seconds, longitude, latitude, missing=0.04, **metadata):
    n = len(seconds)
    pm = np.round(RNG.lognormal(3.0, 0.9, n), 2)
    co = np.round(RNG.gamma(2.0, 1.5, n), 1)
    co[RNG.random(n) < 0.1] = 0
    for values in (pm, co):
        values[RNG.random(n) < missing] = NAN
    flag = np.array(["idle", "cooking", ""])[np.cumsum(RNG.random(n) < 0.12) % 3]
    walk = lambda from_: np.round(from_ + np.cumsum(RNG.normal(0, 2e-4, n)), 6)
    lon, lat = walk(longitude), walk(latitude)
    nowhere = RNG.random(n) < 0.05
    lon[nowhere] = lat[nowhere] = 0
    lat[n // 2] = 91.0
    lon[n // 3] = NAN
    return {
        "name": name,
        "t": utc(start) + np.asarray(seconds, "int64") * 1000,
        "pm": pm,
        "co": co,
        "flag": flag,
        "lon": lon,
        "lat": lat,
        **metadata,
    }


# Across the nights the clocks change; sources that share times, uneven
# intervals, a gap, times written twice, and metadata left blank.
MONITORS = [
    monitor("H1/kitchen", "2026-03-29 00:20", np.arange(80) * 60, -0.128, 51.507,
            place="kitchen", filter="PTFE", installed="2026-03-28 21:15:00", installed_at=utc("2026-03-28 21:15"),
            before=100.123, after=101.456, volume=0.72),
    monitor("H1/outdoor", "2026-03-29 00:10", np.cumsum(RNG.integers(20, 180, 60)), -0.12, 51.5,
            place="outdoor", filter="quartz", installed="2026-03-29 02:20:00", installed_at=utc("2026-03-29 01:20"),
            before=99.5, after=99.75, volume=NAN),
    monitor("H2/kitchen", "2026-03-29 00:00", np.r_[np.arange(25) * 120, np.arange(40, 63) * 120, [600, 720]], -0.13, 51.51,
            place="kitchen", filter="PTFE", installed="2026-03-28T20:00:00+00:00", installed_at=utc("2026-03-28 20:00"),
            before=88.0, after=89.25, volume=1.1),
    monitor("H2/outdoor", "2026-03-29 00:00:30", np.arange(80) * 60, -0.125, 51.505,
            place="outdoor", filter="PTFE", installed="", installed_at=NAN,
            before=90.0, after=NAN, volume=0.0),
    monitor("H3/kitchen", "2026-10-24 23:30", np.arange(45) * 300, -0.122, 51.503, missing=0.0,
            place="kitchen", filter="quartz", installed="2026-10-24 22:00:00", installed_at=utc("2026-10-24 21:00"),
            before=70.0, after=70.5, volume=0.5),
]
for m in MONITORS:
    iso = [pd.Timestamp(int(t), unit="ms").strftime("%Y-%m-%dT%H:%M:%SZ") for t in m["t"]]
    keys = ["place", "filter", "installed_at", "before", "after", "volume"]
    values = {**m, "installed_at": m["installed"]}
    head = [f"{key},{'' if blank(values[key]) else values[key]}" for key in keys]
    head += [""] * (8 - len(head))
    fields = ["pm", "co", "flag", "lon", "lat"]
    write(f"logs/{m['name']}.csv", ["timestamp", *fields], zip(iso, *(m[f].tolist() for f in fields)), head)


def visit_times(n):
    times = []
    for i in range(n):
        if i % 6:
            time = pd.Timestamp("2026-03-28 23:55") + pd.Timedelta(minutes=5 * int(RNG.integers(0, 45)))
        else:
            time = pd.Timestamp("2026-10-24 23:00") + pd.Timedelta(minutes=10 * int(RNG.integers(0, 20)))
        # 01:00 to 02:00 is skipped on one of these nights, twice on the other.
        if time.hour == 1:
            time += pd.Timedelta(hours=1)
        times.append(time.strftime("%Y-%m-%d %H:%M:%S"))
    return sorted(times)


N = 60
VISITS = {
    "timestamp": visit_times(N),
    "v_house": [["H1", "H1 ", " H2", "H2", "H3", "7", "07", "9.0", "h1", ""][i] for i in RNG.integers(0, 10, N)],
    "v_who": [["Ann", "Ben", "Cy, Jr", " Ann", ""][i] for i in RNG.integers(0, 5, N)],
    "v_length": RNG.integers(1, 9, N).astype(float).tolist(),
    "v_score": np.round(RNG.normal(5, 2, N), 1).tolist(),
}
for column, places in (("v_length", (3, 17)), ("v_score", (5, 9, 30))):
    for place in places:
        VISITS[column][place] = NAN
HOMES = {
    "timestamp": [f"2026-01-{day:02d} 08:00:00" for day in range(1, 13)],
    "h_house": ["H1", "H2 ", "H3", "H4", "7", "07", "9", "9.0", "h1", "", "H3", "H1"],
    "h_village": ["Akyem", "Beposo", "Akyem", "Cape", "Cape", "Dome", "Beposo", "", "Dome", "Akyem", "Dome", "Beposo"],
    "h_people": [4.0, 6.0, 3.0, 5.0, 2.0, 7.0, NAN, 8.0, 1.0, 9.0, 3.0, 4.0],
    "h_code": [7.0, 9.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 8.0, NAN],
}
for table, name in ((VISITS, "visits"), (HOMES, "homes")):
    names = ["start" if key == "timestamp" else key[2:] for key in table]
    write(f"{name}/{name}.csv", names, zip(*table.values()))


def rows_of(table):
    rows = [dict(zip(table, row)) for row in zip(*table.values())]
    for row in rows:
        row["timestamp"] = utc(row["timestamp"], ZONE)
    return rows


VISIT, HOME = rows_of(VISITS), rows_of(HOMES)
READING = []
for index, m in enumerate(MONITORS):
    # The schema's calculations, once per source to 12 significant digits.
    kept = lambda value: value if blank(value) else float(f"{value:.12g}")
    sampled = 1.44 if blank(m["volume"]) else m["volume"]
    gravimetric = kept((m["after"] - m["before"]) / sampled * 1000) if sampled else NAN
    factor = kept(gravimetric / np.nanmean(m["pm"]))
    for i in range(len(m["t"])):
        pm = float(m["pm"][i])
        READING.append({
            "timestamp": int(m["t"][i]), "source": index, "home": m["name"][:2], "place": m["place"],
            "m_pm": pm, "m_co": float(m["co"][i]), "m_flag": str(m["flag"][i]),
            "lon": float(m["lon"][i]), "lat": float(m["lat"][i]),
            "elapsed": int(m["t"][i] - m["t"].min()), "installed_at": m["installed_at"],
            "gravimetric": gravimetric, "factor": factor,
            "m_corrected": pm * factor * (0.9 if m["filter"] == "PTFE" else 1),
            "m_in_first": pm * 2 if m["name"][:2] == "H1" else pm,
        })

# --------------------------------------------------------------- the cases

CASES = []


def number(value):
    if isinstance(value, (list, str)):
        return value
    return "" if blank(value) else f"{float(value):.13g}"


def case(name, dataset, steps, columns, rows):
    """A table the app is to make: `rows` as (column values) lists, or None
    where the steps must be refused."""
    CASES.append({"name": name, "dataset": dataset, "steps": steps, "columns": columns, "stops": rows is None})
    if rows is not None:
        write(f"expected/{name}.csv", columns, [[number(value) for value in row] for row in rows])


def edit(**step):
    return {"operation": "column_values", "edit": step}


def calculate(target, expression):
    return edit(Calculate={"target": target, "expression": expression, "kind": "number"})


def only(field, condition):
    return {"operation": "add_filter", "filter": {"field": field, "condition": condition}}


case("schema", "trial", [], ["gravimetric", "factor", "m_corrected", "m_in_first"],
     [[r[c] for c in ("gravimetric", "factor", "m_corrected", "m_in_first")] for r in READING])


# Calculated columns, on the rows a filter leaves.
def calculations():
    below = [r for r in READING if r["m_pm"] < 60]
    column = lambda name: np.array([NAN if blank(r[name]) else r[name] for r in below], float)
    text = lambda name: np.array([r[name] for r in below])
    pm, co, time, elapsed, installed = map(column, ("m_pm", "m_co", "timestamp", "elapsed", "installed_at"))
    has_co = ~np.isnan(co)

    def either(condition, yes, no, known=True):
        return np.where(known, np.where(condition, yes, no), NAN)

    with np.errstate(all="ignore"):
        found = {
            "m_pm - mean(m_pm)": pm - pm.mean(),
            "(m_pm + 2) * m_co ** 2 - m_co % 0.7": (pm + 2) * co**2 - np.fmod(co, 0.7),
            "(1 - m_co) % 1.5": np.fmod(1 - co, 1.5),
            "-m_co ** 2": -(co**2),
            "2 ** 3 ** 0.5 + 10 - 4 - m_pm": 2 ** (3**0.5) + 6 - pm,
            "m_pm / m_co": np.where(co == 0, NAN, pm / co),
            "sum(m_pm) / count(m_co) + max(m_co) - min(m_pm)": np.full(len(pm), pm.sum() / has_co.sum() + np.nanmax(co) - pm.min()),
            "if(m_pm > mean(m_pm), 1, 0)": either(pm > pm.mean(), 1, 0),
            "if(is_missing(m_co), m_pm, m_co)": np.where(has_co, co, pm),
            "if(m_co == 0, 0, m_pm / m_co)": either(co == 0, 0, pm / co, has_co),
            "if((home == 'H1') & ~(place == 'outdoor'), 1, 2)": either((text("home") == "H1") & (text("place") != "outdoor"), 1, 2),
            "if((m_pm > 20) & (m_co > 3), 1, 0)": either((pm > 20) & (co > 3), 1, 0, has_co),
            "if((m_pm > 20) | (m_co > 3), 1, 0)": either((pm > 20) | (co > 3), 1, 0, has_co),
            "if(m_flag == 'cooking', 1, 0)": either(text("m_flag") == "cooking", 1, 0, text("m_flag") != ""),
            "(timestamp - installed_at) / minutes(1)": (time - installed) / MINUTE,
            "(timestamp + hours(m_co) - days(1) - installed_at) / hours(1)": (time + np.round(co * 60 * MINUTE) - installed) / 60 / MINUTE - 24,
            "elapsed / hours(1)": elapsed / 60 / MINUTE,
            "if(elapsed > minutes(30), 1, 0)": either(elapsed > 30 * MINUTE, 1, 0),
            "max(elapsed) / seconds(1)": np.full(len(pm), elapsed.max() / 1000),
            "abs(m_co - 3) + sqrt(m_co) + ln(m_pm) + log10(m_pm) + exp(m_co / 10)":
                abs(co - 3) + np.sqrt(co) + np.log(pm) + np.log10(pm) + np.exp(co / 10),
            "floor(m_co) + 10 * ceil(m_co) + 100 * round(m_co + 0.1)": np.floor(co) + 10 * np.ceil(co) + 100 * np.floor(co + 0.1 + 0.5),
            "sin(m_co) * cos(m_co) + tan(m_co / 10)": np.sin(co) * np.cos(co) + np.tan(co / 10),
            "hour(timestamp)": np.array([shown(t) // (60 * MINUTE) % 24 for t in time], float),
        }
    # 25% of the readings go after the calculations, which keep their values.
    left = pm < 40
    steps = [only("m_pm", {"Lt": {"Number": 60.0}})]
    steps += [calculate(f"x{i}", expression) for i, expression in enumerate(found)]
    steps.append(only("m_pm", {"Lt": {"Number": 40.0}}))
    case("calculated", "trial", steps, [f"x{i}" for i in range(len(found))],
         zip(*(values[left].tolist() for values in found.values())))


calculations()


# Readings of other sources near each row's time.
def matched(row, column, mode, minutes, same, outdoors):
    near = []
    for place, other in enumerate(READING):
        apart = abs(other["timestamp"] - row["timestamp"])
        if (
            other["source"] != row["source"]
            and not blank(other[column])
            and apart <= minutes * MINUTE
            and (not same or other["home"] == row["home"])
            and (not outdoors or other["place"] == "outdoor")
        ):
            near.append((apart, other["timestamp"], other["source"], place, other[column]))
    if not near:
        return NAN
    return min(near)[-1] if mode == "nearest" else float(np.mean([found[-1] for found in near]))


def matches():
    shown_rows = [r for r in READING if r["m_pm"] < 30]
    steps, columns, names = [only("m_pm", {"Lt": {"Number": 30.0}})], [], []
    for column in ("m_pm", "m_co"):
        for mode in ("nearest", "mean"):
            for minutes, same, outdoors in ((0.5, 0, 0), (1, 0, 1), (5, 1, 0), (120, 1, 1), (120, 0, 0)):
                names.append(f"y{len(names)}")
                match = {"target": names[-1], "column": column, "mode": mode, "tolerance_ms": int(minutes * MINUTE), "time": "timestamp"}
                match |= {"same": "home"} if same else {}
                match |= {"from": {"column": "place", "value": "outdoor"}} if outdoors else {}
                steps.append(edit(Match=match))
                columns.append([matched(row, column, mode, minutes, same, outdoors) for row in shown_rows])
    case("matched", "trial", steps, names, zip(*columns))


matches()

# ------------------------------------------------ links to another dataset


class Stop(Exception):
    """A row matches several and nothing decides between them."""


def equal(a, b):
    if blank(a) or blank(b):
        return False
    if isinstance(a, str) and isinstance(b, str):
        return a.strip() == b.strip()
    try:
        return float(a) == float(b)
    except ValueError:
        return False


def meets(row, other, pair):
    column, theirs, rule, within = pair
    a, b = row[column], other[theirs]
    if rule == "equal":
        return equal(a, b)
    if blank(a) or blank(b) or (within is not None and abs(b - a) > within):
        return False
    return {"at_or_before": b <= a, "at_or_after": b >= a, "nearest": True}[rule]


def found(row, others, pairs, condition=None):
    left = [j for j, other in enumerate(others)
            if all(meets(row, other, pair) for pair in pairs) and (condition is None or condition(row, other))]
    for column, theirs, rule, _ in pairs:
        if rule == "nearest" and left:
            nearest = min(abs(others[j][theirs] - row[column]) for j in left)
            left = [j for j in left if abs(others[j][theirs] - row[column]) == nearest]
    return left


def best(row, others, left, several, formula=None):
    """Those of several matches a rule takes: more than one if they tie."""
    if len(left) <= 1 or isinstance(several, str):
        return left
    (rule, by), = several.items()
    value = (lambda j: formula(row, others[j])) if rule == "smallest" else (lambda j: others[j][by["by"]])
    values = {j: value(j) for j in left if not blank(value(j))}
    if not values:
        return left
    wanted = (max if rule == "last" else min)(values.values())
    return [j for j in left if values.get(j) == wanted]


def summary(values, statistic):
    values = [value for value in values if not blank(value)]
    if statistic == "count":
        return float(len(values))
    if not values:
        return NAN
    if statistic == "list":
        if isinstance(values[0], str):
            return ", ".join(sorted({value.strip() for value in values}))
        return ", ".join(f"{value:.13g}" for value in sorted(set(values)))
    return float({"mean": np.mean, "median": np.median, "min": np.min, "max": np.max, "sum": np.sum}[statistic](values))


def brought(others, left, several, columns):
    """The rows a view's row makes, with the columns brought in."""
    if several == "summarise":
        if not left:
            return [[NAN] * len(columns)]
        return [[summary([others[j][column] for j in left], statistic) for column, _, statistic in columns]]
    if not left:
        return [[NAN] * len(columns)]
    if len(left) > 1 and several != "repeat":
        raise Stop
    return [[others[j][column] for column, _, _ in columns] for j in left]


def pairs_of(pairs):
    return [{"column": a, "other": b, "rule": rule, **({} if within is None else {"within": float(within)})} for a, b, rule, within in pairs]


def link(name, dataset, rows, to, others, columns, pairs=(), condition=None, several="stop", formula=None, once=False, before=(), through=None):
    names = [f"z{i}" for i in range(len(columns))]
    step = {
        "dataset": f"{to}.swb", "pairs": pairs_of(pairs), "several": several, "once": once,
        "columns": [{"column": column, "name": n, "kind": "text" if statistic == "list" else kind, **({"summary": statistic} if statistic else {})}
                    for n, (column, kind, statistic) in zip(names, columns)],
    }
    if condition:
        step["condition"] = condition[0]
    if through:
        step["through"] = [{"dataset": f"{hop}.swb", "pairs": pairs_of(by), "several": rule} for hop, _, by, rule in through]
    made, used = [], set()
    try:
        for row in rows:
            if through:
                (_, middle, first, first_rule), (_, _, second, second_rule) = through
                left = set()
                for j in best(row, middle, found(row, middle, first), first_rule):
                    left |= set(best(middle[j], others, found(middle[j], others, second), second_rule))
                left = sorted(left)
            else:
                left = found(row, others, pairs, condition and condition[1])
            left = best(row, others, left, several, formula)
            if once and used & set(left):
                raise Stop
            used |= set(left)
            made += brought(others, left, several, columns)
    except Stop:
        made = None
    # Datetimes are compared as the table shows them.
    for row in made or []:
        for i, (column, kind, _) in enumerate(columns):
            if kind == "datetime" and not blank(row[i]):
                row[i] = shown(row[i])
    case(name, dataset, [*before, edit(Link={"link": step})], names, made)
    if made is not None:
        assert any(not blank(value) for row in made for value in row), name


def links():
    who = [("timestamp", "datetime", None), ("v_who", "text", None), ("v_length", "number", None), ("v_score", "number", None)]
    whos = [("v_score", "number", s) for s in ("count", "mean", "median", "min", "max", "sum", "list")]
    whos += [("v_who", "text", "list"), ("v_who", "number", "count"), ("timestamp", "datetime", "min"), ("timestamp", "datetime", "max")]
    homes = [("timestamp", "datetime", None), ("h_village", "text", None), ("h_house", "text", None), ("h_people", "number", None)]
    homess = [("h_people", "number", s) for s in ("count", "mean", "median", "min", "max", "sum", "list")]
    homess += [("h_village", "text", "list"), ("h_house", "text", "list")]
    home, time = ("home", "v_house", "equal", None), lambda rule, minutes=None: ("timestamp", "timestamp", rule, minutes and minutes * MINUTE)
    few = [r for r in READING if r["m_pm"] < 15]
    start = [only("m_pm", {"Lt": {"Number": 15.0}})]
    visits = lambda name, **rule: link(name, "trial", few, "visits", VISIT, before=start, **rule)
    first = {"first": {"by": "v_score"}}
    visits("before_first", columns=who, pairs=[home, time("at_or_before", 30)], several=first)
    visits("after_first", columns=who, pairs=[home, time("at_or_after")], several=first)
    visits("near_summary", columns=whos, pairs=[home, time("nearest", 5)], several="summarise")
    visits("near_repeat", columns=who, pairs=[home, time("nearest")], several="repeat")
    visits("near_stops", columns=who, pairs=[home, time("nearest")])
    visits("before_summary", columns=whos, pairs=[time("at_or_before", 30)], several="summarise")
    visits("two_orders", columns=whos, several="summarise",
           pairs=[time("at_or_before"), ("m_co", "v_score", "at_or_after", 1.5), ("m_co", "v_length", "nearest", 1.0)])
    # A reading or score left blank leaves the formula with nothing to compare.
    visits("smallest", columns=who, pairs=[home],
           several={"smallest": {"of": "abs(this.m_co - other.v_score) + (this.timestamp - other.timestamp) / days(100)"}},
           formula=lambda a, b: abs(a["m_co"] - b["v_score"]) + (a["timestamp"] - b["timestamp"]) / 8.64e9,
           condition=("this.timestamp - other.timestamp >= minutes(0) & this.m_co >= 0 & other.v_score > 0",
                      lambda a, b: a["timestamp"] >= b["timestamp"] and a["m_co"] >= 0 and b["v_score"] > 0))
    visits("formula", columns=whos, several="summarise",
           condition=("date(this.timestamp) == date(other.timestamp) & this.m_co > other.v_length",
                      lambda a, b: shown(a["timestamp"]) // 86_400_000 == shown(b["timestamp"]) // 86_400_000 and a["m_co"] > b["v_length"]))
    visits("once_stops", columns=who, pairs=[home, time("at_or_before", 30)], several=first, once=True)

    keys = lambda name, **rule: link(name, "visits", VISIT, "homes", HOME, **rule)
    text, code = ("v_house", "h_house", "equal", None), ("v_length", "h_code", "equal", None)
    keys("text_last", columns=homes, pairs=[text], several={"last": {"by": "timestamp"}})
    keys("text_stops", columns=homes, pairs=[text])
    keys("number_repeat", columns=homes, pairs=[code], several="repeat")
    keys("number_text", columns=homess, pairs=[("v_length", "h_house", "equal", None)], several="summarise")
    keys("either", columns=homes, several="repeat",
         condition=("this.v_house == other.h_house | this.v_length == other.h_people",
                    lambda a, b: not any(map(blank, (a["v_house"], b["h_house"], a["v_length"], b["h_people"])))
                    and (equal(a["v_house"], b["h_house"]) or a["v_length"] == b["h_people"])))
    keys("lowered", columns=homess, several="summarise",
         condition=("lower(this.v_house) == lower(other.h_house)",
                    lambda a, b: equal(a["v_house"].lower(), b["h_house"].lower())))

    way = lambda name, first, second, **rule: link(name, "trial", few, "homes", HOME, before=start, through=[
        ("visits", VISIT, *first), ("homes", HOME, *second)], **rule)
    way("way_summary", ([home, time("at_or_before")], "stop"), ([code], "stop"), columns=homess, several="summarise")
    # Several visits are the longest: homes follow from those alone.
    longest = {"last": {"by": "v_length"}}
    assert any(1 < len(best(r, VISIT, found(r, VISIT, [home]), longest)) < len(found(r, VISIT, [home])) for r in few)
    way("way_last", ([home], longest), ([code], {"last": {"by": "h_people"}}), columns=homess, several="summarise")
    way("way_repeat", ([home, time("nearest")], "stop"), ([text], "stop"), columns=homes, several="repeat")
    way("way_first", ([home], first), ([("v_length", "h_people", "nearest", None)], {"first": {"by": "timestamp"}}),
        columns=homes, several={"first": {"by": "timestamp"}})


links()


# Statistics for skewed readings, by place and hour; CO has zeros.
def skewed(values, skip):
    """The geometric statistics, percentiles and count of `values`."""
    values = np.array([value for value in values if not blank(value)])
    met = int((values <= 0).sum())
    above = values[values > 0]
    if (met and not skip) or not len(above):
        geometric = [NAN] * 4
    else:
        logs = np.log(above)
        geometric = [stats.gmean(above), NAN, NAN, NAN]
        if len(above) > 1:
            spread = stats.t.interval(0.9, len(above) - 1, logs.mean(), stats.sem(logs))
            geometric[1:] = [stats.gstd(above) if logs.std() else 1.0, *np.exp(spread)]
    percentiles = np.percentile(values, [2.5, 50, 95]).tolist() if len(values) else [NAN] * 3
    return [*geometric, met, *percentiles]


def aggregations():
    chosen = ["geomean", "geosd", "geoci_low", "geoci_high", "nonpositive", {"percentile": 2.5}, {"percentile": 50}, {"percentile": 95.0}]
    names = ["geomean", "geosd", "geoci90_low", "geoci90_high", "nonpositive", "p2.5", "p50", "p95"]
    for skip in (False, True):
        groups = {}
        for row in READING:
            # The table's rows go by calendar part first.
            groups.setdefault((shown(row["timestamp"]) // (60 * MINUTE) % 24, row["place"], row["home"]), []).append(row)
        steps = [{"operation": "aggregate", "specification": {
            "group_by": ["place", "home"], "values": ["m_pm", "m_co"], "statistics": chosen, "time": None,
            "calendar": {"field": "timestamp", "components": ["hour_of_day"]}, "time_basis": "source_local", "confidence": 90,
            **({"skip_nonpositive": True} if skip else {})}}]
        rows = [skewed([row["m_pm"] for row in group], skip) + skewed([row["m_co"] for row in group], skip) for _, group in sorted(groups.items())]
        assert any(blank(value) for row in rows for value in row) != skip
        case("skewed_left_out" if skip else "skewed", "trial", steps, [f"{column}_{name}" for column in ("m_pm", "m_co") for name in names], rows)


aggregations()
(HERE / "cases.json").write_text(json.dumps(CASES, indent=1) + "\n", newline="\n")

# --------------------------------------------------------------- the plots

PLOTS = []


def plot(name, marks, plot_type, x, y, group=(), before=(), **settings):
    general = {"plot_type": plot_type, "x": [x] if x else [], "y": [y]}
    general |= {key: settings.pop(key) for key in ("rows", "marker", "unit", "low", "high", "color") if key in settings}
    steps = [
        *before,
        {"operation": "plot", "edit": {"section": "general", "settings": general}},
        {"operation": "plot", "edit": {"section": "grouping", "columns": list(group)}},
        {"operation": "plot", "edit": {"section": "components", "settings": settings}},
    ]
    PLOTS.append({"name": name, "steps": steps, "series": marks})


def spread(values, band):
    """How far a band reaches either side of a mean."""
    n = len(values)
    sd = np.std(values, ddof=1)
    return {"sd": sd, "se": sd / n**0.5, "ci": stats.t.ppf(0.975, n - 1) * sd / n**0.5}[band]


def geometric(values, band):
    """A geometric mean and its band, from the logarithms."""
    middle, ends = around(np.log(values), "mean", band)
    return math.exp(middle), None if ends is None else [math.exp(end) for end in ends]


def around(values, centre, band):
    """A line's value and its band across `values`."""
    if centre == "geo_mean":
        return geometric(values, band)
    if centre == "median":
        middle = float(np.median(values))
        ends = np.quantile(values, [0.25, 0.75]) if len(values) > 1 else None
    else:
        middle = float(np.mean(values))
        ends = (middle - spread(values, band), middle + spread(values, band)) if len(values) > 1 else None
    return middle, None if ends is None else [float(end) for end in ends]


PLACES = ["kitchen", "outdoor"]


def lines():
    aggregate = {"operation": "aggregate", "specification": {
        "group_by": ["place"], "values": ["m_pm"], "time": {"field": "timestamp", "amount": 30, "unit": "minute"},
        "statistics": ["mean", "median", "q1", "q3", "std", "se", "ci_low", "ci_high", "geomean", "geosd", "geoci_low", "geoci_high"],
        "time_basis": "source_local"}}
    for band, centre in (("sd", "mean"), ("se", "mean"), ("ci", "mean"), ("iqr", "median"), ("sd", "geo_mean"), ("ci", "geo_mean")):
        series = []
        for place in PLACES:
            windows = {}
            for row in READING:
                if row["place"] == place and not blank(row["m_pm"]):
                    # The hour the clocks repeat has two of each window.
                    at = shown(row["timestamp"]) // (30 * MINUTE) * 30 * MINUTE, shown(row["timestamp"]) - row["timestamp"] == 0
                    windows.setdefault(at, []).append(row["m_pm"])
            series.append([[at, *around(values, centre, band)] for (at, _), values in sorted(windows.items())])
        name, column = f"line_{band}", f"m_pm_{centre.replace('_', '')}"
        plot(name + ("_geometric" if centre == "geo_mean" else ""), series, "line", "window_start", column, ["place"], [aggregate], band=band)


def pairs():
    conditions = ["cooking", "idle"]
    of = {"geo_mean": stats.gmean, "percentile": lambda values: np.percentile(values, 95), "mean": np.mean, "median": np.median, "max": np.max}
    for statistic, across in (("mean", "mean"), ("median", "median"), ("max", "mean"), ("geo_mean", "geo_mean"), ("percentile", "geo_mean")):
        series = []
        for place in PLACES:
            of_pair = {}
            for row in READING:
                if row["place"] == place and row["m_flag"] and not blank(row["m_pm"]):
                    of_pair.setdefault(row["home"], {}).setdefault(row["m_flag"], []).append(row["m_pm"])
            own = {home: {flag: float(of[statistic](values)) for flag, values in flags.items()} for home, flags in of_pair.items()}
            drawn = [[flags.get(flag) for flag in conditions] for _, flags in sorted(own.items())]
            across_pairs = [[row[i] for row in drawn if row[i] is not None] for i in range(len(conditions))]
            series.append({"pairs": drawn, "summary": [float(of[across](values)) if values else None for values in across_pairs]})
        plot(f"paired_{statistic}", series, "paired", "m_flag", "m_pm", ["place"],
             [only("m_flag", "IsPresent")], rows=["home"], statistic=statistic, pair_summary=across)


def starts_by_level(path, level, gap):
    """Rises above `level` with none above it for `gap` before, which must
    lie within the readings."""
    starts = []
    for i in range(1, len(path)):
        time, value = path[i]
        above = [t for t, v in path[:i] if v > level]
        if value > level and path[i - 1][1] <= level and time - path[0][0] >= gap and all(time - t >= gap for t in above):
            starts.append(time)
    return starts


def starts_by_marker(marks, wanted):
    """Where the marker changes to `wanted`, or to any text if empty. What it
    is at first may have begun before the readings did."""
    starts, last = [], marks[0][1]
    for time, mark in marks:
        if mark != last and mark and (not wanted or mark.lower() == wanted.lower()):
            starts.append(time)
        last = mark
    return starts


def events():
    before, after = 6, 15
    options = [
        ("events_ci", {"source": "level", "level": "30", "gap_minutes": 4}, "mean", "ci"),
        ("events_sd", {"source": "level", "level": "25.5", "gap_minutes": 2}, "mean", "sd"),
        ("events_iqr", {"source": "level", "level": "30", "gap_minutes": 4}, "median", "iqr"),
        ("events_cooking", {"source": "marker", "marker_value": "COOKING"}, "mean", "se"),
        ("events_any", {"source": "marker"}, "mean", "ci"),
        ("events_geometric", {"source": "level", "level": "30", "gap_minutes": 4}, "geo_mean", "ci"),
        ("events_geometric_sd", {"source": "level", "level": "30", "gap_minutes": 4}, "geo_mean", "sd"),
    ]
    for name, finding, across, band in options:
        series = []
        for place in PLACES:
            traces = []
            for m in MONITORS:
                if m["place"] != place:
                    continue
                order = np.argsort(m["t"], kind="stable")
                readings = [(int(m["t"][i]), float(m["pm"][i])) for i in order if not blank(float(m["pm"][i]))]
                if finding["source"] == "level":
                    starts = starts_by_level(readings, float(finding["level"]), finding["gap_minutes"] * MINUTE)
                else:
                    starts = starts_by_marker([(int(m["t"][i]), str(m["flag"][i])) for i in order], finding.get("marker_value", ""))
                everything = [(int(m["t"][i]), float(m["pm"][i])) for i in order]
                for start in starts:
                    near = [((t - start) / MINUTE, v) for t, v in everything if -before * MINUTE <= t - start <= after * MINUTE]
                    if any(not blank(v) for _, v in near):
                        traces.append(near)
            # As often as the readings come: the median step between two in turn.
            steps = [b[0] - a[0] for trace in traces for a, b in zip(trace, trace[1:]) if b[0] > a[0] and not blank(a[1]) and not blank(b[1])]
            step = float(np.median(steps))
            moments = []
            for k in range(math.ceil(-before / step), math.floor(after / step) + 1):
                here = []
                for trace in traces:
                    values = [v for t, v in trace if not blank(v) and np.sign(t) * math.floor(abs(t) / step + 0.5) == k]
                    if values:
                        here.append(float(np.mean(values)))
                moments.append([k * step, *(around(here, across, band) if here else (None, None))])
            series.append({"traces": sorted([[t, v] for t, v in trace if not blank(v)] for trace in traces), "summary": moments})
        plot(name, series, "events", "timestamp", "m_pm", ["place"],
             **({"marker": ["m_flag"]} if finding["source"] == "marker" else {}),
             events={**finding, "before_minutes": before, "after_minutes": after, "summary": across, "band": band})


def maps():
    usable = [r for r in READING if not blank(r["lon"]) and not blank(r["lat"]) and abs(r["lon"]) <= 180 and abs(r["lat"]) <= 90
              and (r["lon"], r["lat"]) != (0, 0)]
    colour = lambda row: None if blank(row["m_pm"]) else row["m_pm"]
    plot("map_points", [[[r["lon"], r["lat"], colour(r)] for r in usable]], "map", "m_lon", "m_lat", color=["m_pm"], map_marks="points")

    segments = []
    for source in range(len(MONITORS)):
        track = sorted((r for r in usable if r["source"] == source), key=lambda r: r["timestamp"])
        steps = [b["timestamp"] - a["timestamp"] for a, b in zip(track, track[1:])]
        usual = np.median([step for step in steps if step > 0])
        for a, b, step in zip(track, track[1:], steps):
            ends = [value for value in (colour(a), colour(b)) if value is not None]
            if step <= 5 * usual:
                segments.append([a["lon"], a["lat"], b["lon"], b["lat"], float(np.mean(ends)) if ends else None])
    plot("map_tracks", [segments], "map", "m_lon", "m_lat", color=["m_pm"], map_marks="tracks")

    west, east = min(r["lon"] for r in usable), max(r["lon"] for r in usable)
    south, north = min(r["lat"] for r in usable), max(r["lat"] for r in usable)
    # Metres in a degree of latitude, and of longitude at the middle latitude.
    up, across = 110_574.0, 111_320.0 * math.cos(math.radians((south + north) / 2))
    wider = max((east - west) * across, (north - south) * up)
    default = max(size * 10**power for power in range(6) for size in (1, 2, 5) if size * 10**power <= wider / 40)
    of = {"p95": lambda values: np.percentile(values, 95), "geo_mean": stats.gmean, "mean": np.mean, "median": np.median, "max": np.max}
    for name, typed, statistic in (("map_p95", "200", "p95"), ("map_geometric", "200", "geo_mean"), ("map_mean", "", "mean"), ("map_median", "250", "median"), ("map_max", "90.5", "max"), ("map_count", "100", None)):
        size = float(typed) if typed else default
        width, height = size / across, size / up
        cells = {}
        for r in usable:
            if statistic is None or colour(r) is not None:
                key = (math.floor((r["lon"] - west) / width), math.floor((r["lat"] - south) / height))
                cells.setdefault(key, []).append(r["m_pm"])
        series = [[west + i * width, south + j * height, west + (i + 1) * width, south + (j + 1) * height,
                   float(of[statistic](values)) if statistic else float(len(values))] for (i, j), values in sorted(cells.items())]
        plot(name, [series], "map", "m_lon", "m_lat", map_marks="grid", map_cell=typed,
             **({"color": ["m_pm"], "cell_statistic": "percentile" if statistic == "p95" else statistic} if statistic else {}))


def bars():
    """Each home's CO, which has zeros, with what its error bar reaches."""
    for name, statistic, error, skip, level in (("bar_geo_ci", "geo_mean", "ci95", True, 95), ("bar_geo_sd", "geo_mean", "sd", True, 95),
                                                ("bar_geo_se", "geo_mean", "se", True, 95), ("bar_geo_blank", "geo_mean", "ci95", False, 95),
                                                ("bar_mean", "mean", "ci95", False, 95), ("bar_p90", "percentile", "ci95", False, 90)):
        series = []
        for place in PLACES:
            drawn = []
            for i, home in enumerate(["H1", "H2", "H3"]):
                values = np.array([r["m_co"] for r in READING if r["place"] == place and r["home"] == home and not blank(r["m_co"])])
                if statistic == "geo_mean":
                    if (values <= 0).any() and not skip:
                        continue
                    values = values[values > 0]
                if not len(values):
                    continue
                if statistic == "percentile":
                    drawn.append([i, float(np.percentile(values, level)), None])
                    continue
                value, ends = around(values, statistic, error.replace("95", ""))
                drawn.append([i, value, [value - ends[0], ends[1] - value]])
            series.append(drawn)
        if name == "bar_geo_blank":
            assert not any(series)
            # One household's zeros are filtered away, so it alone has a bar.
            kept = [float(r["m_co"]) for r in READING if r["home"] == "H3" and r["m_co"] > 0]
            value, ends = around(kept, statistic, "ci")
            series = [[[2, value, [value - ends[0], ends[1] - value]]], []]
            shown_only = calculate("co", "if((home == 'H3') & (m_co == 0), 0 / 0, m_co)")
            plot(name, series, "bar", "home", "co", ["place"], [shown_only], statistic=statistic, error_bars=error)
            continue
        plot(name, series, "bar", "home", "m_co", ["place"], statistic=statistic, error_bars=error,
             **({"skip_nonpositive": True} if skip else {}), **({"percentile": level} if level != 95 else {}))


def box(values):
    """What Matplotlib's boxplot draws: the box, whiskers, mean and the rest."""
    of = cbook.boxplot_stats(values)[0]
    return [float(of[key]) for key in ("whislo", "q1", "med", "q3", "whishi", "mean")], sorted(map(float, of["fliers"]))


def units():
    """Boxes, bars and a histogram of one mean per household or activity,
    with the values drawn over them and how many there are."""
    def values(row_is_in, column, unit):
        """The readings of a box, or the mean of each unit's, in order."""
        rows = [row for row in READING if row_is_in(row) and not blank(row[column])]
        if unit is None:
            return sorted(row[column] for row in rows)
        readings = {}
        for row in rows:
            if not blank(row[unit]) and row[unit] != "":
                readings.setdefault(row[unit], []).append(row[column])
        return sorted(math.fsum(of) / len(of) for of in readings.values())

    homes = sorted({row["home"] for row in READING})
    shown_values = {"show_points": True, "show_counts": True}
    for name, unit in (("box_every", None), ("box_activity", "m_flag"), ("box_elapsed", "elapsed")):
        series = []
        for place in PLACES:
            of_home = [values(lambda row: row["place"] == place and row["home"] == home, "m_pm", unit) for home in homes]
            series.append({"boxes": [[i, *box(of), of] for i, of in enumerate(of_home) if of], "counts": [len(of) for of in of_home]})
        plot(name, series, "box", "home", "m_pm", ["place"], unit=[unit] if unit else [], **shown_values)

    by_place = [values(lambda row: row["place"] == place, "m_pm", "home") for place in PLACES]
    drawn = []
    for i, of in enumerate(by_place):
        value, ends = around(of, "mean", "ci")
        drawn.append([i, value, [value - ends[0], ends[1] - value], of])
    plot("bar_household", [{"bars": drawn, "counts": [len(of) for of in by_place]}], "bar", "place", "m_pm", unit=["home"],
         statistic="mean", error_bars="ci95", **shown_values)

    # Sorted by value, a geometric mean of the units whose mean is above zero.
    drawn = []
    for home in homes:
        of = values(lambda row: row["home"] == home, "m_co", "elapsed")
        above = [value for value in of if value > 0]
        value, ends = around(above, "geo_mean", "ci")
        drawn.append([value, [value - ends[0], ends[1] - value], of, len(above)])
    assert any(row[3] < len(row[2]) for row in drawn)
    drawn.sort(key=lambda row: -row[0])
    assert drawn != sorted(drawn, key=lambda row: row[0])
    plot("bar_sorted", [{"bars": [[i, *row[:3]] for i, row in enumerate(drawn)], "counts": [row[3] for row in drawn]}], "bar", "home", "m_co",
         unit=["elapsed"], statistic="geo_mean", skip_nonpositive=True, error_bars="ci95", bar_order="falling", **shown_values)

    of_places = [values(lambda row: row["place"] == place, "m_pm", "elapsed") for place in PLACES]
    edges = np.histogram_bin_edges(np.concatenate(of_places), 20)
    plot("histogram_elapsed", [[[0, int(n)] for n in np.histogram(of, edges)[0]] for of in of_places], "histogram", None, "m_pm", ["place"],
         unit=["elapsed"], bins=20)


def estimates():
    """Aggregate's means and intervals as an estimates plot draws them, with
    the numbers written beside each row."""
    aggregate = {"operation": "aggregate", "specification": {
        "group_by": ["home", "place"], "values": ["m_pm"], "time": None,
        "statistics": ["mean", "ci_low", "ci_high", "geomean", "geoci_low", "geoci_high"], "time_basis": "source_local"}}
    homes = sorted({row["home"] for row in READING})
    for name, centre, ends, order in (("estimates_mean", "mean", "ci95", None), ("estimates_geomean", "geo_mean", "geoci95", "rising")):
        found = {}
        for home in homes:
            for place in PLACES:
                values = [row["m_pm"] for row in READING if row["home"] == home and row["place"] == place and not blank(row["m_pm"])]
                if values:
                    found[home, place] = around(values, centre, "ci")
        drawn = list(homes)
        if order:
            drawn.sort(key=lambda home: np.mean([value for (of, _), (value, _) in found.items() if of == home]))
            assert drawn != homes
        widths = sorted((ends[1] - ends[0]) / 2 for _, ends in found.values())
        decimals = max(0, 1 - math.floor(math.log10(widths[len(widths) // 2])))
        series = []
        for place in PLACES:
            rows = [(i, *found[home, place]) for i, home in enumerate(drawn) if (home, place) in found]
            series.append([[i, value, [value - low, high - value], f"{value:.{decimals}f} ({low:.{decimals}f}, {high:.{decimals}f})"]
                           for i, value, (low, high) in rows])
        column = f"m_pm_{centre.replace('_', '')}"
        plot(name, series, "estimates", "home", column, ["place"], [aggregate], low=[f"m_pm_{ends}_low"], high=[f"m_pm_{ends}_high"],
             **({"bar_order": order} if order else {}))


lines()
bars()
pairs()
events()
maps()
units()
estimates()
(HERE / "plots.json").write_text(json.dumps(PLOTS) + "\n", newline="\n")
print(len(CASES), "tables,", sum(case["stops"] for case in CASES), "of them refused, and", len(PLOTS), "plots")

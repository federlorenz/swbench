"""Counts and shares of rows and households for bar plots, worked out with
Python's sets and SciPy, for src/render/reference_counts.rs to compare.

Run `python make.py` here to write survey.csv and plots.json again; it needs
numpy and scipy. The survey is made up: visits to households, some of them
more than once, that name the fuels they use.
"""

import csv
import itertools
import json
import random
from pathlib import Path

from scipy import stats

HERE = Path(__file__).parent
FUELS = ["charcoal", "firewood", "lpg", "electricity"]
NO_ANSWER = "No answer"

random.seed(20261229)
SURVEY = []
for household in range(60):
    arm = random.choice(["Control", "Stove", "Stove"])
    village = random.choice(["Ajo", "Bem", "Cole", ""])
    favourite = random.sample(FUELS, 2)
    for visit in range(random.choice([1, 1, 2, 3])):
        used = [fuel for fuel in favourite if random.random() < 0.7]
        used += [fuel for fuel in FUELS if fuel not in favourite and random.random() < 0.15]
        if random.random() < 0.1:
            used = []
        # An answer given twice is one answer.
        if used and random.random() < 0.1:
            used.append(used[0])
        SURVEY.append({
            "hhid": "" if random.random() < 0.04 else f"H{household:02}",
            "arm": "" if random.random() < 0.05 else arm,
            "village": village,
            "fuels": " ".join(used),
            "stoves": random.choice(["", "1", "2", "2", "3", "10"]),
        })

with open(HERE / "survey.csv", "w", newline="") as file:
    writer = csv.DictWriter(file, SURVEY[0], lineterminator="\n")
    writer.writeheader()
    writer.writerows(SURVEY)


def answers(row, column, no_answer):
    found = row[column].split(" ") if column == "fuels" else [row[column]]
    found = [answer for answer in found if answer]
    return found or ([NO_ANSWER] if no_answer else [])


def work_out(x, groups, unit, no_answer, panel, share):
    """What each category and group has, and its share with its interval."""
    columns = list(dict.fromkeys([x, *groups]))
    has, left_out, seen, kept = {}, 0, set(), set()
    for number, row in enumerate(SURVEY):
        who = row[unit] if unit else number
        if who == "":
            left_out += 1
            continue
        seen.add(who)
        given = [answers(row, column, no_answer) for column in columns]
        if not all(given):
            left_out += 1
            continue
        kept.add(who)
        for combined in itertools.product(*given):
            answer = dict(zip(columns, combined))
            key = tuple(answer[group] for group in groups)
            has.setdefault((key, answer[x]), set()).add(who)

    categories = sorted({category for _, category in has})
    in_panel = lambda key: key[groups.index(panel)] if panel else None
    series = []
    for key in sorted({key for key, _ in has}):
        beside = {of for of in has if in_panel(of[0]) == in_panel(key)}
        bars = {}
        for category in categories:
            mine = has.get((key, category), set())
            whole = {
                "count": mine,
                "category": set().union(*(has[of] for of in beside if of[1] == category)),
                "group": set().union(*(has[of] for of in has if of[0] == key)),
                "all": set().union(*(has[of] for of in beside)),
            }[share]
            if not whole:
                continue
            if share == "count":
                bars[category] = [len(mine)]
            else:
                test = stats.binomtest(len(mine), len(whole)).proportion_ci(0.95, method="wilson")
                bars[category] = [100 * len(mine) / len(whole), 100 * test.low, 100 * test.high]
        series.append({"key": list(key), "bars": bars})
    # How many each category has, over a panel's groups.
    n = {}
    for (key, category), who in has.items():
        n.setdefault(str(in_panel(key) or ""), {}).setdefault(category, set()).update(who)
    n = {panel: {category: len(who) for category, who in of.items()} for panel, of in n.items()}
    return {"series": series, "n": n, "left_out": [left_out, len(seen - kept) if unit else 0]}


PLOTS = []
for x, groups, panel in [
    ("arm", [], None),
    ("fuels", [], None),
    ("stoves", [], None),
    ("fuels", ["arm"], None),
    ("arm", ["fuels"], None),
    ("arm", ["village"], None),
    ("fuels", ["fuels"], None),
    ("fuels", ["arm", "village"], "village"),
    ("arm", ["fuels", "village"], "village"),
]:
    for unit, no_answer, share in itertools.product([None, "hhid"], [False, True], ["count", "category", "group", "all"]):
        settings = {"x": x, "groups": groups, "panel": panel, "unit": unit, "no_answer": no_answer, "share": share}
        PLOTS.append(settings | work_out(x, groups, unit, no_answer, panel, share))

with open(HERE / "plots.json", "w") as file:
    file.write("[\n" + ",\n".join(json.dumps(plot) for plot in PLOTS) + "\n]\n")
print(len(SURVEY), "visits and", len(PLOTS), "plots")

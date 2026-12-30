"""How many points fall in each density cell of a scatter plot, counted with
NumPy's histogram2d, and the points a coloured one draws, in pandas, for
src/render/reference_scatter.rs to compare.

Run `python make.py` here to write points.csv and plots.json again; it needs
numpy and pandas. The readings are made up: two low-cost sensors beside a
reference, rounded as their logs round them, some of them zero or without a
temperature.
"""

import json
from pathlib import Path

import numpy as np
import pandas as pd

HERE = Path(__file__).parent

rng = np.random.default_rng(20261230)
count = 1500
truth = rng.lognormal(3.0, 0.9, count)
table = pd.DataFrame(
    {
        "room": rng.choice(["Kitchen", "Yard"], count, p=[0.7, 0.3]),
        "brand": rng.choice(["A", "B"], count),
        "reference": np.round(truth * rng.normal(1, 0.05, count), 1),
        "low_cost": np.round(np.clip(truth * 1.3 + rng.normal(2, 6, count), 0, None)),
        "temperature": np.round(rng.normal(24, 4, count), 1),
    }
)
table.loc[rng.random(count) < 0.05, "temperature"] = np.nan
table.to_csv(HERE / "points.csv", index=False)


def shown(view, log_x, log_y):
    """The rows drawn, and where along each axis."""
    x, y = table["reference"], table["low_cost"]
    if view == "agreement":
        return table, (x + y) / 2, y - x
    kept = ((x > 0) | (not log_x)) & ((y > 0) | (not log_y))
    x, y = x[kept], y[kept]
    return table[kept], np.log10(x) if log_x else x, np.log10(y) if log_y else y


plots = []
for view, log_x, log_y in [
    ("values", False, False),
    ("values", True, True),
    ("values", False, True),
    ("agreement", False, False),
]:
    rows, x, y = shown(view, log_x, log_y)
    spans = [(x.min(), x.max()), (y.min(), y.max())]
    for cells in [5, 13, 50]:
        for panel in [None, "room"]:
            panels = {}
            for name in [""] if panel is None else sorted(rows[panel].unique()):
                here = rows.index == rows.index if panel is None else rows[panel] == name
                counts, across, up = np.histogram2d(x[here], y[here], bins=cells, range=spans)
                columns, lines = np.nonzero(counts)
                panels[name] = [
                    [int(c), int(r), int(counts[c, r])] for c, r in zip(columns, lines)
                ]
            plots.append(
                {
                    "view": view,
                    "log_x": log_x,
                    "log_y": log_y,
                    "cells": cells,
                    "panel": panel,
                    "across": [across[0], across[1], across[-1]],
                    "up": [up[0], up[1], up[-1]],
                    "counts": panels,
                }
            )

points = []
for view, log_x, log_y in [("values", False, False), ("values", True, True), ("agreement", False, False)]:
    rows, x, y = shown(view, log_x, log_y)
    for brand in ["A", "B"]:
        here = rows["brand"] == brand
        drawn = pd.DataFrame({"x": x[here], "y": y[here], "value": rows["temperature"][here]})
        drawn = drawn.sort_values(["value", "x", "y"], na_position="first")
        points.append(
            {
                "view": view,
                "log_x": log_x,
                "log_y": log_y,
                "brand": brand,
                "blank": int(drawn["value"].isna().sum()),
                "points": [
                    [float(a), float(b), None if np.isnan(v) else float(v)]
                    for a, b, v in drawn.itertuples(index=False)
                ][::25],
                "count": len(drawn),
            }
        )

(HERE / "plots.json").write_text(json.dumps({"density": plots, "colored": points}) + "\n")
print(len(plots), "density plots,", len(points), "coloured series")

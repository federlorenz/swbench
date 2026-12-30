"""Lines and smooth trends fitted to scatter points, for src/scatter_fit.rs to
compare: least squares and their confidence bands with statsmodels, Deming's
line with SciPy's orthogonal distance regression and its band by leaving out
each point in turn, and the trend with statsmodels' LOWESS.

Run `python make.py` here to write fits.json again; it needs numpy, scipy and
statsmodels. The readings are made up.
"""

import json
import warnings
from pathlib import Path

import numpy as np
import statsmodels.api as sm
from scipy import odr, stats

warnings.filterwarnings("ignore", category=DeprecationWarning)
rng = np.random.default_rng(20261231)


def sensors(count, slope, intercept, noise_x, noise_y, decimals):
    truth = rng.lognormal(3.0, 0.7, count)
    x = np.round(truth + rng.normal(0, noise_x, count), decimals)
    y = np.round(intercept + slope * truth + rng.normal(0, noise_y, count), decimals)
    return x, y


SETS = {
    "both noisy": sensors(300, 1.3, 2.0, 4.0, 5.0, 3),
    # Rounded as logs round them, so many share an X.
    "rounded": sensors(800, 0.8, 5.0, 2.0, 6.0, 0),
    "few": sensors(6, 1.1, 0.0, 1.0, 2.0, 2),
    "three": (np.array([1.0, 2.0, 4.0]), np.array([1.2, 1.9, 4.4])),
    "falling": (lambda x: (x, 90 - 1.5 * x + rng.normal(0, 6, 120)))(rng.normal(20, 5, 120)),
    "large offset": (lambda x: (x + 1e6, 2 * x + 1e6 + rng.normal(0, 1, 60)))(
        rng.uniform(0, 30, 60)
    ),
}
# A curve with a few wild readings.
x = np.sort(rng.uniform(0, 100, 400))
y = 40 * np.sin(x / 18) + 60 + rng.normal(0, 5, 400)
y[::37] += 300
SETS["curve"] = (x, y)
# Most readings alike, so that most lie on the trend exactly.
x = rng.uniform(0, 50, 200)
SETS["mostly flat"] = (x, np.where(rng.random(200) < 0.2, rng.normal(10, 4, 200), 7.0))


def deming(x, y, ratio):
    dx, dy = x - x.mean(), y - y.mean()
    a, b, c = (dy**2).sum() - ratio * (dx**2).sum(), (dx * dy).sum(), 4 * ratio
    slope = (a + np.sqrt(a**2 + c * b**2)) / (2 * b)
    return slope, y.mean() - slope * x.mean()


def deming_case(x, y, ratio, at):
    n = len(x)
    slope, intercept = deming(x, y, ratio)
    # The same line, found by moving it until the distances are least.
    model = odr.Model(
        lambda beta, x: beta[0] * x + beta[1],
        fjacb=lambda beta, x: np.vstack([x, np.ones_like(x)]),
        fjacd=lambda beta, x: np.full_like(x, beta[0]),
    )
    search = odr.ODR(
        odr.RealData(x - x.mean(), y - y.mean(), sx=1.0, sy=np.sqrt(ratio)),
        model,
        beta0=[slope * 0.9, 1.0],
        sstol=1e-15,
        partol=1e-15,
        maxit=1000,
    )
    search.set_job(deriv=3)
    found = search.run()
    assert np.allclose(found.beta, [slope, 0], rtol=1e-6, atol=1e-6), (found.beta, slope)
    # Leaving out each point in turn.
    lines = np.array([deming(np.delete(x, i), np.delete(y, i), ratio) for i in range(n)])
    t = stats.t.ppf(0.975, n - 2)

    def interval(value, without):
        error = np.sqrt((n - 1) / n * ((without - without.mean()) ** 2).sum())
        return [value - t * error, value + t * error]

    band = [interval(intercept + slope * at_x, lines[:, 1] + lines[:, 0] * at_x) for at_x in at]
    return slope, intercept, interval(slope, lines[:, 0]), band


def least_squares_case(x, y, constant, at):
    # Centred, as statsmodels' own pseudoinverse loses digits at large offsets.
    centre = x.mean() if constant else 0.0
    design = (lambda v: np.column_stack([np.ones_like(v), v - centre])) if constant else (
        lambda v: v[:, None]
    )
    fit = sm.OLS(y, design(x)).fit()
    slope = fit.params[-1]
    band = fit.get_prediction(design(np.asarray(at))).conf_int(alpha=0.05)
    intercept = fit.params[0] - slope * centre if constant else 0.0
    return slope, intercept, fit.conf_int()[-1].tolist(), band.tolist()


lines, trends = [], []
for name, (x, y) in SETS.items():
    at = np.linspace(x.min(), x.max(), 5).tolist()
    methods = [("least squares", None), ("zero", None)] + [("deming", r) for r in [0.25, 1.0, 4.0]]
    for method, ratio in methods:
        if method == "deming":
            slope, intercept, interval, band = deming_case(x, y, ratio, at)
        else:
            slope, intercept, interval, band = least_squares_case(x, y, method != "zero", at)
        lines.append(
            {
                "set": name,
                "method": method,
                "ratio": ratio,
                "slope": slope,
                "intercept": intercept,
                "slope_interval": interval,
                "at": at,
                "band": band,
            }
        )
    for span in [20, 67, 100]:
        if len(x) * span < 300:
            continue
        smooth = sm.nonparametric.lowess(
            y, x, frac=span / 100, it=3, delta=0.01 * np.ptp(x), return_sorted=True
        )
        trends.append({"set": name, "span": span, "x": smooth[:, 0].tolist(), "y": smooth[:, 1].tolist()})

sets = {name: np.column_stack(points).tolist() for name, points in SETS.items()}
(Path(__file__).parent / "fits.json").write_text(
    json.dumps({"sets": sets, "lines": lines, "trends": trends}) + "\n"
)
print(len(lines), "lines and", len(trends), "trends of", len(sets), "sets")

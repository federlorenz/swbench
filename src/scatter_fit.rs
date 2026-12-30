//! Lines and smooth trends fitted to scatter points, and Bland–Altman
//! agreement, as used to compare a sensor with a reference.

/// A straight line `y = slope · x + intercept` fitted to points: by least
/// squares, or by Deming's method, which allows for errors in both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearFit {
    pub slope: f64,
    /// Zero for a line through the origin.
    pub intercept: f64,
    /// For an ordinary fit, the squared correlation of X and Y. For a fit
    /// through zero, 1 − Σ(y − ŷ)² / Σy², as Excel and R's `lm(y ~ 0 + x)`
    /// report it: the line is measured against zero, not against the mean.
    pub r_squared: f64,
    pub count: usize,
    pub method: FitMethod,
}

/// How a line was fitted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FitMethod {
    LeastSquares,
    ThroughZero,
    /// With the variance of Y's errors over that of X's.
    Deming(f64),
}

/// The sums a line is fitted to: means, and sums of squares and products
/// about them.
#[derive(Clone, Copy, Debug, Default)]
struct Moments {
    n: f64,
    x: f64,
    y: f64,
    xx: f64,
    xy: f64,
    yy: f64,
}

impl Moments {
    /// Of points with finite coordinates. Two passes: centring first keeps
    /// sums of large readings exact.
    fn new(points: &[(f64, f64)]) -> Self {
        let mut all = Self::default();
        for (x, y) in finite(points) {
            all.n += 1.0;
            all.x += x;
            all.y += y;
        }
        all.x /= all.n;
        all.y /= all.n;
        for (x, y) in finite(points) {
            let (dx, dy) = (x - all.x, y - all.y);
            all.xx += dx * dx;
            all.xy += dx * dy;
            all.yy += dy * dy;
        }
        all
    }

    /// The slope that minimizes the squared distances to the line, those
    /// along Y counted `ratio` times less than those along X. None where
    /// the line would be vertical.
    fn deming_slope(&self, ratio: f64) -> Option<f64> {
        let difference = self.yy - ratio * self.xx;
        let root = (difference * difference + 4.0 * ratio * self.xy * self.xy).sqrt();
        // Whichever form does not subtract two numbers alike.
        let slope = if difference < 0.0 {
            2.0 * ratio * self.xy / (root - difference)
        } else {
            (difference + root) / (2.0 * self.xy)
        };
        slope.is_finite().then_some(slope)
    }
}

fn finite(points: &[(f64, f64)]) -> impl Iterator<Item = (f64, f64)> + '_ {
    points
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite())
}

/// How uncertain a fitted line is: at each X, a 95% confidence interval of
/// the line itself, not of single points around it. Points are taken as
/// independent of each other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Uncertainty {
    line: LinearFit,
    /// The X about which the variances below are given.
    centre: f64,
    /// The variance of the line's height at `centre`, of its slope, and
    /// their covariance.
    height: f64,
    slope: f64,
    both: f64,
    /// Student's t for the points left after fitting the line.
    t: f64,
}

impl Uncertainty {
    /// The interval of the line's height at `x`.
    pub fn at(&self, x: f64) -> (f64, f64) {
        let from = x - self.centre;
        let variance = self.height + 2.0 * from * self.both + from * from * self.slope;
        self.around(self.line.at(x), variance)
    }

    /// The interval of the slope.
    pub fn slope(&self) -> (f64, f64) {
        self.around(self.line.slope, self.slope)
    }

    fn around(&self, value: f64, variance: f64) -> (f64, f64) {
        let half = self.t * variance.max(0.0).sqrt();
        (value - half, value + half)
    }

    /// The slope's and intercept's intervals, for the plot.
    pub fn summary(&self) -> String {
        let written =
            |(low, high): (f64, f64)| format!("{} to {}", significant(low), significant(high));
        let slope = written(self.slope());
        match self.line.method {
            FitMethod::ThroughZero => format!("95% interval: slope {slope}"),
            _ => format!(
                "95% intervals: slope {slope}, intercept {}",
                written(self.at(0.0))
            ),
        }
    }
}

impl LinearFit {
    /// Deming's line, for X and Y that both have errors: `ratio` is the
    /// variance of Y's errors over that of X's. None with fewer than two
    /// finite points, or where the line would be vertical.
    pub fn deming(points: &[(f64, f64)], ratio: f64) -> Option<Self> {
        let all = Moments::new(points);
        if all.n < 2.0 {
            return None;
        }
        let slope = all.deming_slope(ratio)?;
        Some(Self {
            slope,
            intercept: all.y - slope * all.x,
            r_squared: match all.yy == 0.0 {
                true => 1.0,
                false => (all.xy * all.xy / (all.xx * all.yy)).min(1.0),
            },
            count: all.n as usize,
            method: FitMethod::Deming(ratio),
        })
    }

    /// How uncertain the line is, given the points it was fitted to. For
    /// Deming's line it is worked out by leaving out each point in turn
    /// (the jackknife), for the others by the usual
    /// formulas. None with too few points.
    pub fn uncertainty(&self, points: &[(f64, f64)]) -> Option<Uncertainty> {
        let all = Moments::new(points);
        let residual = || -> f64 { finite(points).map(|(x, y)| (y - self.at(x)).powi(2)).sum() };
        let (left, centre, height, slope, both) = match self.method {
            FitMethod::LeastSquares => {
                let left = all.n - 2.0;
                let variance = residual() / left;
                (left, all.x, variance / all.n, variance / all.xx, 0.0)
            }
            FitMethod::ThroughZero => {
                let left = all.n - 1.0;
                let squares: f64 = finite(points).map(|(x, _)| x * x).sum();
                (left, 0.0, 0.0, residual() / left / squares, 0.0)
            }
            FitMethod::Deming(ratio) => {
                if all.n < 3.0 {
                    return None;
                }
                // Each line without one point, as its height at the mean of
                // X and its slope.
                let without = |x: f64, y: f64| {
                    let (dx, dy) = (x - all.x, y - all.y);
                    let share = all.n / (all.n - 1.0);
                    let slope = Moments {
                        xx: all.xx - dx * dx * share,
                        xy: all.xy - dx * dy * share,
                        yy: all.yy - dy * dy * share,
                        ..all
                    }
                    .deming_slope(ratio)?;
                    Some(((slope * dx - dy) / (all.n - 1.0), slope))
                };
                let mut mean = (0.0, 0.0);
                for (x, y) in finite(points) {
                    let line = without(x, y)?;
                    mean = (mean.0 + line.0 / all.n, mean.1 + line.1 / all.n);
                }
                let (mut height, mut slope, mut both) = (0.0, 0.0, 0.0);
                for (x, y) in finite(points) {
                    let line = without(x, y)?;
                    let (a, b) = (line.0 - mean.0, line.1 - mean.1);
                    height += a * a;
                    slope += b * b;
                    both += a * b;
                }
                let scale = (all.n - 1.0) / all.n;
                (
                    all.n - 2.0,
                    all.x,
                    height * scale,
                    slope * scale,
                    both * scale,
                )
            }
        };
        (left >= 1.0).then(|| Uncertainty {
            line: *self,
            centre,
            height,
            slope,
            both,
            t: crate::query::student_t::quantile(0.975, left),
        })
    }

    /// Fit points with finite coordinates. None with fewer than two such
    /// points, or when X does not vary (or, through zero, is all zero).
    pub fn new(points: &[(f64, f64)], through_origin: bool) -> Option<Self> {
        let finite = || finite(points);
        let count = finite().count();
        if count < 2 {
            return None;
        }
        if through_origin {
            let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
            for (x, y) in finite() {
                xx += x * x;
                xy += x * y;
                yy += y * y;
            }
            if xx == 0.0 {
                return None;
            }
            let slope = xy / xx;
            let residual: f64 = finite().map(|(x, y)| (y - slope * x).powi(2)).sum();
            let r_squared = if yy == 0.0 { 1.0 } else { 1.0 - residual / yy };
            return Some(Self {
                slope,
                intercept: 0.0,
                r_squared,
                count,
                method: FitMethod::ThroughZero,
            });
        }
        let Moments {
            x: mean_x,
            y: mean_y,
            xx,
            xy,
            yy,
            ..
        } = Moments::new(points);
        if xx == 0.0 {
            return None;
        }
        let slope = xy / xx;
        // Y that does not vary lies on the fitted line exactly.
        let r_squared = if yy == 0.0 {
            1.0
        } else {
            (xy * xy / (xx * yy)).min(1.0)
        };
        Some(Self {
            slope,
            intercept: mean_y - slope * mean_x,
            r_squared,
            count,
            method: FitMethod::LeastSquares,
        })
    }

    pub fn at(&self, x: f64) -> f64 {
        self.slope * x + self.intercept
    }

    /// Such as `y = 1.023x + 0.4127`, to four significant figures.
    pub fn equation(&self) -> String {
        self.equation_of("x", "y")
    }

    /// The equation with X and Y named, such as `log₁₀ y` for a fit made
    /// on a log axis.
    fn equation_of(&self, x: &str, y: &str) -> String {
        let slope = significant(self.slope);
        let gap = if x.contains(' ') { " " } else { "" };
        if self.intercept == 0.0 {
            return format!("{y} = {slope}{gap}{x}");
        }
        let sign = if self.intercept < 0.0 { '−' } else { '+' };
        format!(
            "{y} = {slope}{gap}{x} {sign} {}",
            significant(self.intercept.abs())
        )
    }

    /// The equation, R² and count, for the plot.
    pub fn summary(&self) -> String {
        self.summary_on(false, false)
    }

    /// The summary of a fit made on log axes, where it fits log10 of the
    /// values: a power law on two log axes.
    pub fn summary_on(&self, log_x: bool, log_y: bool) -> String {
        let name = |log: bool, axis: &'static str| {
            if log {
                format!("log₁₀ {axis}")
            } else {
                axis.to_owned()
            }
        };
        let line = format!(
            "{}, R² = {:.3}, n = {}",
            self.equation_of(&name(log_x, "x"), &name(log_y, "y")),
            self.r_squared,
            self.count
        );
        match self.method {
            FitMethod::Deming(ratio) => {
                format!("Deming: {line}, error ratio {}", significant(ratio))
            }
            _ => line,
        }
    }
}

/// A smooth trend through points: Cleveland's LOWESS, a straight line fitted
/// around each X to the nearest `span` percent of the points, those further
/// away counting less, then three times more with outliers counting less.
/// As in R's `lowess`, it is worked out at points a hundredth of the range of
/// X apart and joined by straight lines, which are the corners returned.
/// None with fewer than three finite points, or where X does not vary.
pub fn trend(points: &[(f64, f64)], span: u32) -> anyhow::Result<Option<Vec<(f64, f64)>>> {
    let mut points: Vec<(f64, f64)> = finite(points).collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let count = points.len();
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return Ok(None);
    };
    let range = last.0 - first.0;
    if count < 3 || range <= 0.0 {
        return Ok(None);
    }
    let near = (count * span as usize / 100).clamp(2, count);
    let step = 0.01 * range;
    // Where the line is worked out: each at most a step from the one before,
    // unless no point is so near.
    let mut anchors = vec![0];
    while let Some(&anchor) = anchors.last() {
        let x = points[anchor].0;
        let beyond = points.partition_point(|point| point.0 <= x);
        if beyond == count {
            break;
        }
        let reach = points.partition_point(|point| point.0 <= x + step);
        anchors.push(beyond.max(reach - 1));
    }
    let mut trust = vec![1.0; count];
    let mut corners: Vec<(f64, f64)> = Vec::with_capacity(anchors.len());
    for round in 0..4 {
        corners.clear();
        let mut left = 0;
        for &anchor in &anchors {
            crate::records::check_cancelled()?;
            let (x, y) = points[anchor];
            while left + near < count && x > (points[left].0 + points[left + near].0) / 2.0 {
                left += 1;
            }
            let nearest = left..left + near;
            let height = local_line(&points[nearest.clone()], &trust[nearest], x, range);
            corners.push((x, height.unwrap_or(y)));
        }
        if round == 3 {
            break;
        }
        // Points further from the trend than most count less next time.
        let mut corner = 0;
        let residuals: Vec<f64> = points
            .iter()
            .map(|&(x, y)| {
                while corner + 2 < corners.len() && x > corners[corner + 1].0 {
                    corner += 1;
                }
                let ((x0, y0), (x1, y1)) = (corners[corner], corners[corner + 1]);
                let share = (x - x0) / (x1 - x0);
                (y - (share * y1 + (1.0 - share) * y0)).abs()
            })
            .collect();
        let middle = median(&mut residuals.clone());
        for (trust, residual) in trust.iter_mut().zip(&residuals) {
            let far = match middle == 0.0 {
                true => f64::from(u8::from(*residual > 0.0)),
                false => (residual / (6.0 * middle)).min(1.0),
            };
            *trust = (1.0 - far * far).powi(2);
        }
    }
    Ok(Some(corners))
}

/// The height at `x` of the line fitted to `points`, weighted by how near
/// they are and by `trust`. None where fewer than two of them count.
fn local_line(points: &[(f64, f64)], trust: &[f64], x: f64, range: f64) -> Option<f64> {
    let radius = (x - points[0].0).max(points[points.len() - 1].0 - x);
    let weights = || {
        points.iter().zip(trust).map(move |(&(at, y), trust)| {
            // Points all at `x` count alike.
            let far = if radius > 0.0 {
                (at - x).abs() / radius
            } else {
                0.0
            };
            let near = 1.0 - far * far * far;
            (at - x, y, near * near * near * trust)
        })
    };
    let (mut all, mut sum_x, mut sum_y, mut counted) = (0.0, 0.0, 0.0, 0);
    for (at, y, weight) in weights() {
        all += weight;
        sum_x += weight * at;
        sum_y += weight * y;
        counted += usize::from(weight > 1e-12);
    }
    if counted < 2 {
        return None;
    }
    let (mean_x, mean_y) = (sum_x / all, sum_y / all);
    let (mut xx, mut xy) = (0.0, 0.0);
    for (at, y, weight) in weights() {
        xx += weight * (at - mean_x) * (at - mean_x);
        xy += weight * (at - mean_x) * (y - mean_y);
    }
    // Points as good as at one X have no slope to go by.
    let slope = if xx / all > 1e-12 * range * range {
        xy / xx
    } else {
        0.0
    };
    Some(mean_y - slope * mean_x)
}

/// The median, reordering `values`, of which there is at least one.
fn median(values: &mut [f64]) -> f64 {
    let half = values.len() / 2;
    let even = values.len().is_multiple_of(2);
    let (below, &mut upper, _) = values.select_nth_unstable_by(half, f64::total_cmp);
    match even {
        true => (below.iter().copied().fold(f64::NEG_INFINITY, f64::max) + upper) / 2.0,
        false => upper,
    }
}

/// Bland–Altman agreement of Y with X: the mean difference (bias) and the
/// limits within which 95% of differences are expected, bias ± 1.96 times
/// their standard deviation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agreement {
    pub bias: f64,
    /// Sample standard deviation of the differences.
    pub sd: f64,
    pub count: usize,
}

impl Agreement {
    /// The multiple of the standard deviation that the limits lie at.
    pub const LIMIT: f64 = 1.96;

    /// From the differences of points with finite coordinates; None with
    /// fewer than two.
    pub fn new(points: &[(f64, f64)]) -> Option<Self> {
        let differences: Vec<f64> = points
            .iter()
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .map(|(x, y)| y - x)
            .collect();
        if differences.len() < 2 {
            return None;
        }
        let n = differences.len() as f64;
        let bias = differences.iter().sum::<f64>() / n;
        let variance = differences
            .iter()
            .map(|difference| (difference - bias).powi(2))
            .sum::<f64>()
            / (n - 1.0);
        Some(Self {
            bias,
            sd: variance.sqrt(),
            count: differences.len(),
        })
    }

    /// The lower and upper limits of agreement.
    pub fn limits(&self) -> (f64, f64) {
        (
            self.bias - Self::LIMIT * self.sd,
            self.bias + Self::LIMIT * self.sd,
        )
    }

    pub fn summary(&self) -> String {
        let (low, high) = self.limits();
        format!(
            "bias = {}, limits {} to {}, n = {}",
            significant(self.bias),
            significant(low),
            significant(high),
            self.count
        )
    }
}

/// How far Y is from X, such as a sensor from a reference instrument:
/// the mean difference Y − X (bias), the mean absolute difference (MAE)
/// and the root mean square difference (RMSE).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ErrorMetrics {
    pub bias: f64,
    pub mae: f64,
    pub rmse: f64,
    pub count: usize,
}

impl ErrorMetrics {
    /// From the points with finite coordinates; None without any.
    pub fn new(points: &[(f64, f64)]) -> Option<Self> {
        let differences: Vec<f64> = points
            .iter()
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .map(|(x, y)| y - x)
            .collect();
        if differences.is_empty() {
            return None;
        }
        let n = differences.len() as f64;
        Some(Self {
            bias: differences.iter().sum::<f64>() / n,
            mae: differences.iter().map(|d| d.abs()).sum::<f64>() / n,
            rmse: (differences.iter().map(|d| d * d).sum::<f64>() / n).sqrt(),
            count: differences.len(),
        })
    }

    pub fn summary(&self) -> String {
        format!(
            "Y − X: bias = {}, MAE = {}, RMSE = {}, n = {}",
            significant(self.bias),
            significant(self.mae),
            significant(self.rmse),
            self.count
        )
    }
}

/// Bland–Altman coordinates: the mean of X and Y, and Y − X.
pub fn agreement_point((x, y): (f64, f64)) -> (f64, f64) {
    ((x + y) / 2.0, y - x)
}

/// Four significant figures, without trailing zeros or exponent noise, with
/// a true minus sign in front.
pub fn significant(value: f64) -> String {
    significant_figures(value, 4)
}

/// `figures` significant figures (at least one), as [`significant`] writes
/// four.
pub fn significant_figures(value: f64, figures: usize) -> String {
    if value == 0.0 || !value.is_finite() {
        return format!("{}", if value == 0.0 { 0.0 } else { value });
    }
    let figures = figures.max(1);
    let magnitude = value.abs().log10().floor() as i32;
    let text = if !(-4..6).contains(&magnitude) {
        let text = format!("{value:.precision$e}", precision = figures - 1);
        match text.split_once('e') {
            Some((mantissa, exponent)) if mantissa.contains('.') => {
                let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
                format!("{mantissa}e{exponent}")
            }
            _ => text,
        }
    } else {
        let decimals = (figures as i32 - 1 - magnitude).max(0) as usize;
        let text = format!("{value:.decimals$}");
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text
        }
    };
    match text.strip_prefix('-') {
        Some(magnitude) => format!("−{magnitude}"),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn least_squares_matches_numpy() {
        // np.polyfit(x, y, 1) and np.corrcoef(x, y)[0, 1] ** 2.
        let points = [(1.0, 2.1), (2.0, 3.9), (3.0, 6.2), (4.0, 7.8), (5.0, 10.1)];
        let fit = LinearFit::new(&points, false).unwrap();
        assert!((fit.slope - 1.99).abs() < 1e-12, "{fit:?}");
        assert!((fit.intercept - 0.05).abs() < 1e-12, "{fit:?}");
        assert!((fit.r_squared - 0.997_305_328_9).abs() < 1e-9, "{fit:?}");
        assert_eq!(fit.count, 5);
        assert_eq!(fit.equation(), "y = 1.99x + 0.05");

        // np.linalg.lstsq(x[:, None], y): slope Σxy / Σx² = 110.2 / 55.
        let origin = LinearFit::new(&points, true).unwrap();
        assert!((origin.slope - 110.2 / 55.0).abs() < 1e-12);
        assert_eq!(origin.intercept, 0.0);
        let residual: f64 = points
            .iter()
            .map(|(x, y)| (y - origin.slope * x).powi(2))
            .sum();
        let total: f64 = points.iter().map(|(_, y)| y * y).sum();
        assert!((origin.r_squared - (1.0 - residual / total)).abs() < 1e-15);
        assert_eq!(origin.equation(), "y = 2.004x");

        // Readings near a large offset fit as well as small ones.
        let shifted: Vec<_> = points.iter().map(|(x, y)| (x + 1e9, y + 1e9)).collect();
        let fit = LinearFit::new(&shifted, false).unwrap();
        assert!((fit.slope - 1.99).abs() < 1e-6, "{fit:?}");

        // Too few points, or X that does not vary, give no line.
        assert!(LinearFit::new(&[(1.0, 1.0)], false).is_none());
        assert!(LinearFit::new(&[(1.0, 1.0), (1.0, 2.0)], false).is_none());
        assert!(LinearFit::new(&[(1.0, f64::NAN), (2.0, 2.0)], false).is_none());
        let negative = LinearFit {
            slope: -0.5,
            intercept: -12.345_67,
            r_squared: 0.5,
            count: 3,
            method: FitMethod::LeastSquares,
        };
        assert_eq!(negative.equation(), "y = −0.5x − 12.35");
    }

    #[test]
    fn agreement_limits_use_the_sample_deviation() {
        let points = [(10.0, 11.0), (20.0, 19.5), (30.0, 32.0), (40.0, 41.5)];
        let agreement = Agreement::new(&points).unwrap();
        // Differences 1, −0.5, 2, 1.5: mean 1, sample SD sqrt(7/6).
        assert!((agreement.bias - 1.0).abs() < 1e-15);
        assert!((agreement.sd - (7.0_f64 / 6.0).sqrt()).abs() < 1e-15);
        let (low, high) = agreement.limits();
        assert!((high - low - 2.0 * 1.96 * agreement.sd).abs() < 1e-12);
        assert_eq!(agreement_point((10.0, 11.0)), (10.5, 1.0));
        assert_eq!(
            agreement.summary(),
            "bias = 1, limits −1.117 to 3.117, n = 4"
        );
    }

    #[test]
    fn numbers_keep_four_significant_figures() {
        assert_eq!(significant(1.023456), "1.023");
        assert_eq!(significant(0.000_123_456), "0.0001235");
        assert_eq!(significant(12_345.6), "12346");
        assert_eq!(significant(2.0), "2");
        assert_eq!(significant(-0.5), "−0.5");
        assert_eq!(significant(1.5e-7), "1.5e-7");
        assert_eq!(significant(0.0), "0");
        assert_eq!(significant_figures(21.3456, 3), "21.3");
        assert_eq!(significant_figures(1234.6, 3), "1235");
        assert_eq!(significant_figures(-0.04567, 2), "−0.046");
    }

    #[test]
    fn error_metrics_of_y_against_x() {
        // Differences 1, −1, 3: bias 1, MAE 5/3, RMSE √(11/3).
        let points = [(0.0, 1.0), (2.0, 1.0), (4.0, 7.0), (f64::NAN, 3.0)];
        let errors = ErrorMetrics::new(&points).unwrap();
        assert_eq!((errors.bias, errors.count), (1.0, 3));
        assert!((errors.mae - 5.0 / 3.0).abs() < 1e-12);
        assert!((errors.rmse - (11.0f64 / 3.0).sqrt()).abs() < 1e-12);
        assert_eq!(
            errors.summary(),
            "Y − X: bias = 1, MAE = 1.667, RMSE = 1.915, n = 3"
        );
        assert!(ErrorMetrics::new(&[(f64::NAN, 1.0)]).is_none());
    }

    #[derive(serde::Deserialize)]
    struct Reference {
        sets: std::collections::BTreeMap<String, Vec<(f64, f64)>>,
        lines: Vec<Line>,
        trends: Vec<Trend>,
    }

    #[derive(serde::Deserialize)]
    struct Line {
        set: String,
        method: String,
        ratio: Option<f64>,
        slope: f64,
        intercept: f64,
        slope_interval: (f64, f64),
        at: Vec<f64>,
        band: Vec<(f64, f64)>,
    }

    #[derive(serde::Deserialize)]
    struct Trend {
        set: String,
        span: u32,
        x: Vec<f64>,
        y: Vec<f64>,
    }

    /// `tests/reference/fits`, which `make.py` works out with statsmodels
    /// and SciPy.
    fn reference() -> Reference {
        serde_json::from_str(&std::fs::read_to_string("tests/reference/fits/fits.json").unwrap())
            .unwrap()
    }

    fn close(found: f64, expected: f64, of: f64) -> bool {
        (found - expected).abs() <= 1e-9 * of.abs().max(1.0)
    }

    #[test]
    fn lines_and_their_bands_match_statsmodels_and_odr() {
        let reference = reference();
        assert_eq!(reference.lines.len(), 40);
        for line in &reference.lines {
            let name = format!("{} {} {:?}", line.set, line.method, line.ratio);
            let points = &reference.sets[&line.set];
            let fit = match line.method.as_str() {
                "deming" => LinearFit::deming(points, line.ratio.unwrap()),
                method => LinearFit::new(points, method == "zero"),
            }
            .unwrap();
            assert!(close(fit.slope, line.slope, 1.0), "{name}: {fit:?}");
            assert!(
                close(fit.intercept, line.intercept, points[0].0),
                "{name}: {fit:?}"
            );
            let band = fit.uncertainty(points).unwrap();
            let (low, high) = band.slope();
            let (from, to) = line.slope_interval;
            assert!(
                close(low, from, 1.0) && close(high, to, 1.0),
                "{name}: {low} to {high}, not {from} to {to}"
            );
            for (&x, &(from, to)) in line.at.iter().zip(&line.band) {
                let (low, high) = band.at(x);
                assert!(
                    close(low, from, from) && close(high, to, to),
                    "{name} at {x}: {low} to {high}, not {from} to {to}"
                );
            }
        }
    }

    #[test]
    fn trends_match_statsmodels() {
        let reference = reference();
        assert!(reference.trends.len() > 20);
        for expected in &reference.trends {
            let name = format!("{} {}%", expected.set, expected.span);
            let corners = trend(&reference.sets[&expected.set], expected.span)
                .unwrap()
                .unwrap();
            assert!(corners.len() <= 202, "{name}");
            for (&x, &y) in expected.x.iter().zip(&expected.y) {
                let after = corners
                    .partition_point(|corner| corner.0 < x)
                    .clamp(1, corners.len() - 1);
                let ((x0, y0), (x1, y1)) = (corners[after - 1], corners[after]);
                let found = y0 + (y1 - y0) * (x - x0) / (x1 - x0);
                assert!(close(found, y, y), "{name} at {x}: {found}, not {y}");
            }
        }
    }

    #[test]
    fn a_line_with_errors_in_both_lies_between_the_two_least_squares() {
        let points = [(1.0, 2.1), (2.0, 3.9), (3.0, 6.9), (4.0, 7.1), (5.0, 10.1)];
        let turned: Vec<_> = points.iter().map(|(x, y)| (*y, *x)).collect();
        let by_x = LinearFit::new(&points, false).unwrap().slope;
        let by_y = 1.0 / LinearFit::new(&turned, false).unwrap().slope;
        let both = LinearFit::deming(&points, 1.0).unwrap();
        assert!(by_x < both.slope && both.slope < by_y);
        // X without error gives least squares, and Y without error the
        // least squares of X.
        let exact = |ratio| LinearFit::deming(&points, ratio).unwrap().slope;
        assert!((exact(1e9) - by_x).abs() < 1e-6 && (exact(1e-9) - by_y).abs() < 1e-6);
        // Turning the axes round turns the line round.
        let round = LinearFit::deming(&turned, 1.0).unwrap();
        assert!((round.slope * both.slope - 1.0).abs() < 1e-12);
        assert!(both.summary().starts_with("Deming: y = "));
        assert!(both.summary().ends_with("n = 5, error ratio 1"));
        // A line that would be vertical, or points that do not differ.
        assert!(LinearFit::deming(&[(1.0, 1.0), (1.0, 2.0)], 1.0).is_none());
        assert!(LinearFit::deming(&[(1.0, 1.0), (1.0, 1.0)], 1.0).is_none());
        assert!(LinearFit::deming(&[(1.0, 1.0)], 1.0).is_none());
        let flat = LinearFit::deming(&[(1.0, 3.0), (2.0, 3.0), (4.0, 3.0)], 1.0).unwrap();
        assert_eq!((flat.slope, flat.intercept), (0.0, 3.0));
        // Two points leave nothing to judge a line by.
        let two = &points[..2];
        for fit in [LinearFit::new(two, false), LinearFit::deming(two, 1.0)] {
            assert!(fit.unwrap().uncertainty(two).is_none());
        }
        let zero = LinearFit::new(two, true).unwrap();
        let text = zero.uncertainty(two).unwrap().summary();
        assert!(text.starts_with("95% interval: slope "), "{text}");
    }

    #[test]
    fn a_trend_needs_points_that_differ_along_x() {
        assert_eq!(trend(&[], 67).unwrap(), None);
        assert_eq!(trend(&[(1.0, 1.0), (2.0, 2.0)], 67).unwrap(), None);
        assert_eq!(trend(&[(1.0, 1.0); 5], 67).unwrap(), None);
        // Along a straight line it is that line, with gaps and repeats.
        let line: Vec<_> = [0.0, 0.0, 0.1, 5.0, 5.0, 5.0, 90.0, 91.0, 100.0]
            .map(|x| (x, 2.0 * x + 1.0))
            .into();
        for (x, y) in trend(&line, 67).unwrap().unwrap() {
            assert!((y - (2.0 * x + 1.0)).abs() < 1e-9, "{x} {y}");
        }
        // Many points at one X take their weighted mean there.
        let mut repeats = vec![(1.0, 4.0); 50];
        repeats.extend([(1.0, 6.0), (2.0, 5.0), (3.0, 5.0)]);
        let corners = trend(&repeats, 20).unwrap().unwrap();
        assert!((corners[0].1 - 4.0).abs() < 0.05, "{corners:?}");
    }
}

# Plot types

Choose the type under **General**. Each type asks for its own columns there, and has its own options under **Plot options**. Each example below is a saved view in the demo: open it to see its steps under **History** and change them.

- **Line**: readings or means over time.
- **Scatter**: one measurement against another, such as a sensor against a reference, with fitted lines and agreement statistics.
- **Box**: the spread of readings in each category, as boxes or violins.
- **Bar**: a statistic for each category, with error bars, or how many rows or households there are and their shares.
- **Histogram**: how often values occur, as bars, an exceedance curve or a cumulative distribution.
- **Heatmap**: a statistic in a grid, such as hour of day against site.
- **Paired**: each pair, such as a household, across conditions, such as before and after.
- **Events**: readings around each event, such as each time cooking starts.
- **Map**: readings where they were taken. See **Maps**.
- **Estimates**: estimates with their own intervals, such as a model's results, as a forest plot.
- **Timeline**: states over time, such as cooking or idle, with a row for each household, monitor or anything else.

## Line

Readings over time, or over a number such as elapsed hours or the hour of day. **X axis** takes one or more datetime columns, or numeric ones; **Y axis** one or more numeric columns. Each group, and each Y column, gets its own line.

![A line plot of every PM2.5 reading, a line for each site.](pm25-by-site.png)

[[demo: Help: PM2.5 by site]]

- After an aggregation, **Plot options → Band** shades a spread around each line of means: ± standard deviation, ± standard error or the confidence interval, from the columns the aggregation adds (`_std`, `_se`, `_ci95_low` and `_ci95_high`), or the interquartile range around medians (`_q1`, `_q3`).
- Lines break at gaps in the logging, and readings with no neighbour show as dots (see **Plots**).
- Over a datetime X, the axis labels dates concisely, as Matplotlib does, with the shared date under the right end.

![Hourly mean PM2.5 at each site, with the 95% confidence interval as a band.](hourly-means.png)

[[demo: Help: Hourly means]]

## Scatter

One numeric column against another, a marker per reading: for comparing a sensor with a reference (reference on X, sensor on Y), or one quantity with another.

![PM2.5 against the monitors' temperature, with a least-squares line and its equation for each site: R² near zero shows PM2.5 hardly follows temperature here.](scatter.png)

[[demo: Help: PM2.5 against temperature]]

- **Fitted line**: a straight line through each group's points. **Least squares** (`y = ax + b`, or through zero, `y = ax`) takes X as exact, as with a reference instrument; **Deming** allows for errors in both (see below). **Write equation and R² in the plot** lists each group's equation, R² and point count.
- **95% confidence band** shades how uncertain the line itself is, and writes its slope's and intercept's intervals with the equation. It takes the points as independent of each other. Readings minutes apart are not, so the band comes out too narrow: aggregate them first, such as to one value per household or day.
- **Smooth trend (LOWESS)** draws a dashed curve that follows the points without assuming a shape. Where it leaves the straight line, a straight line does not suit the points. **Share of points for each part** makes it smoother or more detailed.
- **1:1 line (Y = X)**: a dashed line where the two agree.
- **Show → Bland–Altman** plots each point's mean of X and Y against Y − X, with the mean difference (bias) and the limits of agreement (bias ± 1.96 standard deviations).
- **Write bias, MAE and RMSE of Y − X** lists, for each group, how far Y is from X: the mean difference (bias), the mean absolute difference (MAE) and the root mean square difference (RMSE), in Y's unit. Put the sensor on Y and the reference on X to evaluate a sensor; with **Match readings** the two can come from different monitors.
- Markers' shape, size and opacity are set under **Style → Series** (**Marker**, **Marker size**, **Opacity**); translucent markers darken where readings pile up.

### When both sensors have errors

Least squares takes X as exact. When X is also noisy, as when two low-cost sensors are compared, the line comes out too flat. **Fitted line → Deming** allows for errors in both, but needs to be told how large they are: the **Error variance ratio, Y ÷ X**, the variance of Y's measurement errors divided by that of X's.

- `1`: both are equally noisy, such as two units of one model.
- `4`: Y's errors are twice as large as X's (2² = 4).
- To find it, run two units of each sensor side by side. The variance of the differences between two units, halved, is that sensor's error variance.

SWBench asks for the ratio, never assumes one, and writes it beside the equation. On log axes it is the ratio for the logs of the readings, so `1` means the same percentage error in both. Give it in papers too, as the slope depends on it.

### Points coloured by a column

**Colour by**, under **General**, gives each point the colour of its number or time in another column, with a colour bar:

- by relative humidity, it shows whether a sensor reads high when the air is damp;
- by **Datetime**, it shows whether a sensor drifts: early and late points lie apart.

Points without a value there are grey. Points are drawn in a mixed order, the same each time, so that neither high nor late values cover the others. Groups then have no colours of their own: show them as panels to tell them apart. Where a fitted line or limits of agreement are drawn for several groups, the legend stays, to name the lines.

To give each value of a text column a colour, group by it instead.

### Too many points to tell apart

**Plot options → Marks → Density** draws a grid instead of the points: each cell's colour is how many points fall in it, of every group in the panel.

- **Cells across and up** sets how fine the grid is: 50 at first, from 5 to 200. It spans all the points, and every panel has the same cells, so their counts compare. With typed axis limits that show only part of the points, use more cells.
- **Log colour scale** tells sparse cells apart where a few cells hold most of the points, as with readings that are mostly low.
- Fitted lines, limits of agreement and errors are still worked out from the points themselves.
- A PDF of a density plot stays small, however many points there are.

**Colour from** and **Colour to** fix either colour bar's range, as dates where it shows times, and **Style → Heatmap cells** sets the colour map.

## Box

The spread of readings in each category of the text X columns (or one box per Y column without any): the quartiles as the box, the median as a line, and whiskers to the furthest reading within 1.5 times the box's height.

![PM2.5 at each site as a box plot.](pm25-distribution.png)

[[demo: Help: PM2.5 distribution]]

- **Show outliers** draws the readings beyond the whiskers; **Show means** marks each box's mean.
- **Violins** draws each box as a violin: the shape of the readings' distribution from the lowest to the highest, around a slim box of the quartiles with a light dot at the median. A violin shows what a box hides, such as two clusters of readings (a kitchen with and without cooking). Each violin is scaled to the same width, so compare shapes, not areas.
- With grouping, each category gets a box per group, side by side.
- See **Categories** below for several X columns, and for leaving out or reordering categories.

## Bar

A statistic for each category of the text X columns: **Statistic** is the mean (the default), median, sum, count, minimum, maximum, geometric mean or any percentile.

![Mean PM2.5 at each site, with 95% confidence intervals as error bars.](bar.png)

[[demo: Help: Mean PM2.5 by site]]

- **Error bars** on means: standard deviation, standard error or a 95% confidence interval (Student's t, so it is wide for a few readings). On geometric means they are those of the logarithms, turned back.
- **Stack groups** stacks the groups' bars instead of setting them side by side.
- **Style → Points** draws a point and its error bar for each category instead of a bar.
- **Horizontal** lays the plot on its side, with categories down the Y axis.
- **Order** sorts the categories by value, rising or falling.

## Counts and shares

A bar plot can also count rows, such as the households that use each fuel. Under **General**, choose **Bars show → How many rows**: no Y column is needed, and the categories can be text answers or any other column.

- **Count each … once** counts households, or whatever the column names, rather than rows, so a household visited three times counts once.
- **Several answers in** names a column whose cells can hold more than one answer, such as `firewood lpg`, which then counts under both. Answers are separated by spaces in ODK's own values, and by semicolons in its labels.
- **Plot options → Show** gives the count, or the share of each category, of each group, or of everything. For the share of each arm's households that use each fuel, put the fuels along X, group by arm, and choose **Share of each group**.
- Rows without an answer are left out, and **Plot options** says how many. **Show blanks as “No answer”** counts them instead.
- **Stack groups** stacks bars that share a whole. Others stand side by side, and a note says why.
- **95% intervals** on shares are Wilson's. They take what is counted as independent, so count households rather than visits.

## Values, group sizes and one value per household

For box and bar plots:

- **General → One value per** makes each household, or whatever the column names, count once: the plot takes the mean of its readings in each category and group first. Without it, a thousand readings from eight households give an error bar for a thousand. Histograms have it too.
- **Plot options → Show points** draws each value over its box or bar, spread sideways where many are alike.
- **Plot options → Write group sizes** writes how many values there are, as `n = 24`, under each category, with one number for each group in the legend's order.

## Categories

Box, bar and estimates plots take any number of text X columns under **General → Categories (X axis)**.

- With two or more, each combination of their values that occurs gets its own box or bar, named like `site-a · room-1`, and the axis is titled with the columns, like `site · room`.
- Combinations are sorted by the first column ticked, then the next. To change which comes first, untick a column and tick it again: it moves last.
- Rows missing any of the columns are left out.

Once the plot is shown, **Categories shown** under the **Apply plot settings** button lists its categories:

- Untick a category to leave it out of the plot; **Show all** brings them back.
- **⬆** and **⬇** move a category along the axis; **Reset order** sorts them again.
- Press **Apply categories**. The choice is saved with the view, and applies to box, bar and estimates plots alike.
- Bars sorted by value under **Plot options → Order** keep that order; the order chosen here applies with **Category order**.

## Histogram

How often values occur: each Y column's readings counted in equal bins (20 by default) shared by every group.

![A histogram of PM2.5 for each site, overlaid.](histogram.png)

[[demo: Help: PM2.5 histogram]]

- **Layout**: groups overlaid, stacked or drawn as steps. **Scale**: counts, percentages or densities, and **Share of** what the percentages divide by.
- **View → Exceedance curve** draws, for each group, the share of readings above each value, from 100% down to 0%. A vertical reference line at a guideline adds each group's share above it.
- **View → Cumulative distribution (ECDF)** draws the complement: the share of readings at or below each value, rising from 0% to 100%. It compares whole distributions, such as exposures by stove type: a curve further right is higher throughout. A vertical reference line adds each group's share at or below it.

## Heatmap

A grid of cells, each coloured by a statistic of the readings with its column and row values. **Columns (X axis)** and **Rows (Y axis)** each take a text, number or datetime column, and **Colour by** a numeric one. Aggregating first gives the familiar patterns: hour of day against weekday, or a day's **Window start** against hour of day.

![Mean PM2.5 by hour of day as a heatmap: hours across, sites down, after aggregating by the calendar part hour of day.](heatmap.png)

[[demo: Help: Hourly heatmap]]

- **Cell statistic**: mean, median, sum, count, minimum or maximum.
- **Write values in cells**, and **Mark cells below** to outline cells under a value in red.
- The colour bar replaces the legend; **Style → Heatmap cells** chooses the colour map (Viridis, Magma, Cividis, Greys or Coolwarm).

## Paired

One line for each pair, such as a household, across the values of a condition column, such as baseline and follow-up. **Conditions (X axis)** and **Pairs (one line each)** each take a text, number or datetime column, and **Y axis** a numeric one.

![Each hour's mean PM2.5 at site-a and site-b, one faint line per hour, and their mean in bold.](paired.png)

[[demo: Help: Hours at both sites]]

- Each line runs through a statistic of the pair's readings at each condition (**Statistic of each pair**: mean by default).
- **Summary line** draws a bold line through the mean or median of the pairs at each condition.
- Each group, such as a trial arm, gets its own block of conditions, side by side.

The demo has no households, so its example pairs each hour's mean at the two sites: every line rising from site-a to site-b shows that site-b was higher that hour.

## Events

The readings around events, such as cooking starting, over the minutes from each event's start. **Time (X axis)** takes a datetime column and **Y axis** numeric ones.

![PM2.5 around the evening's rise above 20 µg/m³ at both sites: each event's trace, their mean and ± one standard deviation.](events.png)

[[demo: Help: PM2.5 events]]

- **Events from → Rise above a level**: an event starts where readings rise above **Level** after at least the **Quiet gap** (60 minutes by default) at or below it.
- **Events from → Marker column changes**: an event starts where a **Marker column**, such as a SUMs cooking column or a status, changes to **Marker value** (or to any value that is set).
- **Window before** and **Window after** (30 and 120 minutes) set the span drawn around each start; the time before is shaded and the start marked.
- **Each event's trace** draws every event faintly, **Summary line** their mean or median, and **Band** a spread around it, which needs two events. A box gives each group's number of events.

The demo's events start where PM2.5 first rises above 20 µg/m³ in the evening, once at each site. With only two events, its band is ± one standard deviation: a 95% confidence interval from two events would be very wide.

## Map

Readings at their positions, from longitude and latitude columns, as points, as each source's track, or as a grid of cells, coloured by a measurement or by group, at true proportions, with a scale bar. A map can have GeoJSON overlays, such as a study area's boundary, and a background image or a fetched street map. See **Maps**.

## Estimates

Estimates with their own intervals, one table row each, as a forest plot. The app draws the numbers as they are and calculates nothing. They can come from **Aggregate**, or from a CSV of a model's results made in R or Python and imported as its own dataset.

- **General**: choose the columns that name the rows, the column of estimates, and the columns of **Interval from** and **Interval to**. The interval's columns fill themselves in when their names are Aggregate's or usual ones, such as `conf.low` and `conf.high`. Check them.
- **No-effect line** draws a dashed line at 0 for differences or at 1 for ratios. For ratios, also tick **Log X** under **Axes**.
- **Write numbers** writes each estimate beside its row, such as `1.23 (0.98, 1.54)`.
- Rows stand in the table's order, or sorted by value under **Order**. Groups, such as crude and adjusted models, stand side by side on a row.
- Two rows with the same name in the same group stop the plot: group or name the rows by the column that tells them apart.

## Timeline

Coloured blocks along time show how long each row stayed in each state, such as cooking or idle, or which stove was in use. Times without readings are left blank.

Under **General**:

- **Time (X axis)**: a datetime column.
- **Rows**: any columns. One row for each of their values, or combinations of values: household, monitor, village, or household and stove together. Columns under **Grouping** that make no panels name rows too.
- **State (colour)**: a column of text, yes or no, or a few codes. Make a number into states first with **Calculate column values**, such as `if(pm25 > 35, "high", "low")`.
- **Monitor**: what each reading is from. Leave it if every file is one monitor's; choose the column if one file holds several, or their states would run into each other.

With **Panel mode**, each panel shows only the rows it has, such as the households of one study arm.

**Gaps.** A state lasts until its monitor's next reading. If that comes after more than twice the monitor's usual time between readings, it is a gap: the state lasts only the usual time, and what follows is blank. If a logger writes only when something changes, silences are normal: tick **Set how long a silence is a gap** and type a longer time. The lengths used are written under **General** once the plot is drawn.

**Several monitors in one row**, such as two stoves in one household:

- Where they agree, the row shows their state.
- Where they do not, it shows **More than one state** in dark grey, and **General** says for how long. Add a column to **Rows**, such as the stove, to tell them apart.
- Where some were silent, the block is thin.

Under **Plot options**:

- **One row for each day** draws each day over the hours from 0 to 24, to show whether something happens at the same time every day. It is best for one household at a time.
- **Order of rows** sorts them by name or by first reading.

A spell too short to see is drawn one pixel wide, on top of longer ones, so a brief cooking event shows in a plot of weeks. Do not read its length from such a plot.

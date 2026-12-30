//! The spells a timeline draws: how long each row's sources stayed in each
//! state, from the states read one reading at a time.
use super::*;
use crate::table_view::heading;
use std::collections::BTreeSet;

/// What a stretch is called where a row's sources disagree.
pub const SEVERAL_STATES: &str = "More than one state";

/// What such a stretch's series has in place of its state's column: it tells
/// it from a state that happens to be called so, and comes after every other.
const NO_COLUMN: &str = "\u{10ffff}";

/// The most states a timeline shows: more could not be told apart.
pub const MAX_STATES: usize = 30;

/// A stretch of one state in one row, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spell {
    /// Its place in [`Timeline::rows`].
    pub row: u32,
    pub from: i64,
    pub to: i64,
    /// Whether every source of the row that was recording then has a state.
    pub whole: bool,
}

/// The spells of one state, in time order within each row.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub spells: Vec<Spell>,
    /// Each row's values of the row columns, in order.
    pub rows: std::sync::Arc<Vec<Vec<Value>>>,
    pub told: Told,
}

/// What a timeline has to tell beside its picture, over the whole plot.
/// Times are in milliseconds, summed over the rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Told {
    /// The silences that count as gaps are longer than this: the shortest
    /// and longest over the sources. None where no source has two readings.
    pub gap: Option<(i64, i64)>,
    /// How long any state is known for.
    pub known: i64,
    /// How long a row's sources were in more than one state.
    pub several: i64,
    /// How long some of a row's sources were silent while others were not.
    pub partly: i64,
    /// Readings whose state is blank.
    pub blank: usize,
}

/// A reading: its real time, the time shown (its source's clock), and its
/// state, None where it is blank.
type Reading = (i64, i64, Option<u32>);

/// One source's spells, and from when to when it was recording.
#[derive(Debug, Default)]
struct Recorded {
    spells: Vec<(i64, i64, u32)>,
    from: i64,
    to: i64,
}

/// The usual (median) time between a source's readings, in time order.
fn usual_interval(readings: &[Reading]) -> Option<i64> {
    let mut intervals: Vec<i64> = readings
        .windows(2)
        .map(|pair| pair[1].0 - pair[0].0)
        .filter(|&interval| interval > 0)
        .collect();
    crate::length::median(&mut intervals)
}

/// A source's spells. A reading's state lasts until the next reading, unless
/// that comes after more than `gap`: then, as after the last, it lasts the
/// `usual` interval, as readings do for time-weighted means.
fn recorded(readings: &[Reading], usual: i64, gap: i64) -> Recorded {
    let mut spells: Vec<(i64, i64, u32)> = Vec::new();
    let mut to = i64::MIN;
    let mut next = 0;
    for (index, &(real, shown, state)) in readings.iter().enumerate() {
        // The next reading at a later time: those at one time, of a source
        // that says two things at once, last as long as each other.
        while next < readings.len() && readings[next].0 <= real {
            next += 1;
        }
        let lasts = readings
            .get(next)
            .map(|later| later.0 - real)
            .filter(|&wait| wait <= gap)
            .unwrap_or(usual.min(gap));
        let end = shown + lasts;
        to = to.max(end);
        let Some(state) = state else {
            continue;
        };
        let alone = index == 0 || readings[index - 1].0 < real;
        match spells.last_mut().filter(|_| alone) {
            Some(last) if last.1 == shown && last.2 == state => last.1 = end,
            _ => spells.push((shown, end, state)),
        }
    }
    let from = readings.iter().map(|reading| reading.1).min();
    Recorded {
        spells,
        from: from.unwrap_or_default(),
        to,
    }
}

/// A stretch of a row: its state, None where its sources have several, and
/// whether all those recording have one.
type Stretch = (i64, i64, Option<u32>, bool);

/// The stretches of a row, from its sources' own spells.
fn together(sources: &[Recorded]) -> Vec<Stretch> {
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Change {
        State(u32),
        Known,
        Recording,
    }
    // Each change's time, what changes and by how much.
    let mut changes: Vec<(i64, Change, i32)> = Vec::new();
    let mut change = |from: i64, to: i64, what: Change| {
        if from < to {
            changes.push((from, what, 1));
            changes.push((to, what, -1));
        }
    };
    for source in sources {
        change(source.from, source.to, Change::Recording);
        // Where the source has any state, once however many it has.
        let mut known: Vec<(i64, i64)> = Vec::new();
        let mut spells = source.spells.clone();
        spells.sort_unstable();
        for (from, to, state) in spells {
            change(from, to, Change::State(state));
            match known.last_mut() {
                Some(last) if from <= last.1 => last.1 = last.1.max(to),
                _ => known.push((from, to)),
            }
        }
        for (from, to) in known {
            change(from, to, Change::Known);
        }
    }
    changes.sort_unstable();
    let mut states: BTreeMap<u32, i32> = BTreeMap::new();
    let (mut known, mut recording) = (0, 0);
    let mut stretches: Vec<Stretch> = Vec::new();
    for (index, &(time, what, by)) in changes.iter().enumerate() {
        match what {
            Change::State(state) => {
                let count = states.entry(state).or_default();
                *count += by;
                if *count == 0 {
                    states.remove(&state);
                }
            }
            Change::Known => known += by,
            Change::Recording => recording += by,
        }
        let Some(&(until, ..)) = changes.get(index + 1).filter(|next| next.0 > time) else {
            continue;
        };
        let state = match states.len() {
            0 => continue,
            1 => states.keys().next().copied(),
            _ => None,
        };
        let whole = known == recording;
        match stretches.last_mut() {
            Some(last) if last.1 == time && last.2 == state && last.3 == whole => last.1 = until,
            _ => stretches.push((time, until, state, whole)),
        }
    }
    stretches
}

/// A timeline's series: one for each state in each panel, and one for where
/// a row's sources have more than one.
pub(super) fn prepare(
    workspace: &Path,
    revision: &Revision,
    table: &TableSettings,
    plot: &PlotSettings,
    available: &[String],
) -> Result<Vec<PlotSeries>> {
    let general = &plot.general;
    let mut fields = Vec::new();
    let mut include = |name: &str| {
        if let Some(position) = fields.iter().position(|column| column == name) {
            return position;
        }
        fields.push(name.to_owned());
        fields.len() - 1
    };
    let group_slots: Vec<_> = plot.groups.iter().map(|name| include(name)).collect();
    let row_slots: Vec<_> = general.rows.iter().map(|name| include(name)).collect();
    let (Some(time), Some(state)) = (general.x.first(), general.state.first()) else {
        bail!("Select the time (X axis) and the state");
    };
    let time_slot = include(time);
    let state_slot = include(state);
    let has = |name: &str| available.iter().any(|field| field == name);
    let id_slot = match general.monitor.first() {
        Some(monitor) => Some(include(monitor)),
        None => has(IDENTIFIER).then(|| include(IDENTIFIER)),
    };
    // Gaps are found in real time, whatever clock the readings show.
    let real_slot = (time == "timestamp"
        && !table.is_aggregated()
        && table.time_basis == crate::table_view::TimeBasis::SourceLocal
        && revision.has_local_time())
    .then(|| include("timestamp_utc"));
    let window = table
        .aggregation_time_bin()
        .filter(|_| time == WINDOW_START)
        .map(|bin| bin.width_ms());
    let mut projection = table.clone();
    projection.sort = None;
    projection.fields = Some(fields);
    let index = ViewIndex::new(workspace, revision, &projection)?;

    let mut states: Vec<Value> = Vec::new();
    let mut state_ids: BTreeMap<Value, u32> = BTreeMap::new();
    type Sources = BTreeMap<Value, Vec<Reading>>;
    let mut rows: BTreeMap<(Vec<Value>, Vec<Value>), Sources> = BTreeMap::new();
    let mut told = Told::default();
    index.for_each_batch(workspace, revision, |source, batch| {
        let fallback = source.map_or(Value::Missing, |source| {
            Value::Text(source.tags.get(IDENTIFIER).unwrap_or(&source.key).clone())
        });
        for (offset, row) in batch.into_iter().enumerate() {
            if offset % 4096 == 0 {
                check_cancelled()?;
            }
            let Value::Timestamp(shown) = row[time_slot] else {
                continue;
            };
            let real = match real_slot.map(|slot| &row[slot]) {
                Some(Value::Timestamp(real)) => *real,
                _ => shown,
            };
            let state = match &row[state_slot] {
                Value::Missing => {
                    told.blank += 1;
                    None
                }
                value => Some(match state_ids.get(value) {
                    Some(&id) => id,
                    None => {
                        ensure!(
                            states.len() < MAX_STATES,
                            "{} holds more than {MAX_STATES} different values, too many to tell \
                             apart as states. Turn it into a few with Map column values, or with \
                             a calculated column such as if({state} > 35, \"high\", \"low\").",
                            heading(state)
                        );
                        let id = states.len() as u32;
                        states.push(value.clone());
                        state_ids.insert(value.clone(), id);
                        id
                    }
                }),
            };
            let values = |slots: &[usize]| slots.iter().map(|&slot| row[slot].clone()).collect();
            let source = id_slot
                .map(|slot| &row[slot])
                .filter(|id| **id != Value::Missing)
                .unwrap_or(&fallback);
            let sources = rows
                .entry((values(&group_slots), values(&row_slots)))
                .or_default();
            match sources.get_mut(source) {
                Some(readings) => readings.push((real, shown, state)),
                None => {
                    sources.insert(source.clone(), vec![(real, shown, state)]);
                }
            }
        }
        Ok(())
    })?;

    // A source with a single reading takes the usual interval of the others.
    let mut usuals = Vec::new();
    for sources in rows.values_mut() {
        for readings in sources.values_mut() {
            check_cancelled()?;
            readings.sort_by_key(|reading| reading.0);
            usuals.push(window.or_else(|| usual_interval(readings)));
        }
    }
    let mut known: Vec<i64> = usuals.iter().copied().flatten().collect();
    let fallback = crate::length::median(&mut known);
    let typed = general
        .gap_minutes
        .map(|minutes| i64::from(minutes) * 60_000);

    let names: BTreeSet<&Vec<Value>> = rows.keys().map(|(_, row)| row).collect();
    let row_ids: BTreeMap<Vec<Value>, u32> = names.into_iter().cloned().zip(0..).collect();
    let mut spells: BTreeMap<(Vec<Value>, Option<u32>), Vec<Spell>> = BTreeMap::new();
    let mut usuals = usuals.into_iter();
    for ((groups, row), sources) in rows {
        let row = row_ids[&row];
        let mut each = Vec::with_capacity(sources.len());
        for readings in sources.into_values() {
            check_cancelled()?;
            // With no two readings of any, only a typed gap says how long a
            // reading can stand for.
            let usual = usuals.next().flatten().or(fallback).or(typed);
            // Twice the usual time, as for time-weighted means.
            let gap = typed.or(usual.map(|usual| 2 * usual));
            if let Some(gap) = gap {
                let (least, most) = told.gap.unwrap_or((gap, gap));
                told.gap = Some((least.min(gap), most.max(gap)));
            }
            each.push(recorded(&readings, usual.unwrap_or(0), gap.unwrap_or(0)));
        }
        for (from, to, state, whole) in together(&each) {
            told.known += to - from;
            if state.is_none() {
                told.several += to - from;
            }
            if !whole {
                told.partly += to - from;
            }
            spells
                .entry((groups.clone(), state))
                .or_default()
                .push(Spell {
                    row,
                    from,
                    to,
                    whole,
                });
        }
    }
    ensure!(
        !spells.is_empty() || states.is_empty(),
        "No source has two readings, so how long each state lasts is not known. Under General, \
         set how long a silence can be before it is a gap."
    );
    let rows = std::sync::Arc::new(row_ids.into_keys().collect::<Vec<_>>());
    let mut series: Vec<_> = spells
        .into_iter()
        .map(|((groups, id), spells)| {
            let value = id.map(|id| states[id as usize].clone());
            let identity = LineIdentity {
                x: time.clone(),
                y: match value {
                    Some(_) => state.clone(),
                    None => NO_COLUMN.to_owned(),
                },
                groups: plot
                    .groups
                    .iter()
                    .cloned()
                    .zip(groups)
                    .chain([(
                        state.clone(),
                        value.unwrap_or_else(|| Value::Text(SEVERAL_STATES.to_owned())),
                    )])
                    .collect(),
            };
            PlotSeries {
                label: identity.entry(PlotType::Timeline, &[]).label(general),
                identity,
                data: SeriesData::Timeline(Timeline {
                    spells,
                    rows: rows.clone(),
                    told,
                }),
                bands: Bands::default(),
                time_x: true,
                marker_changes: Vec::new(),
            }
        })
        .collect();
    // The states in order, and where there are several after them all.
    series.sort_by(|a, b| {
        let key = |series: &PlotSeries| {
            let identity = &series.identity;
            let (groups, state) = identity.groups.split_at(identity.groups.len() - 1);
            (
                groups.to_vec(),
                identity.is_several_states(),
                state.to_vec(),
            )
        };
        key(a).cmp(&key(b))
    });
    Ok(series)
}

impl LineIdentity {
    /// What has a colour and a legend entry of its own: the line without the
    /// columns that split the plot into panels, or a timeline's state alone,
    /// which is the same in every panel and row.
    pub fn entry(&self, plot_type: PlotType, panel_variables: &[String]) -> Self {
        if plot_type != PlotType::Timeline {
            return self.without(panel_variables);
        }
        Self {
            x: self.x.clone(),
            y: self.y.clone(),
            groups: self.groups.last().cloned().into_iter().collect(),
        }
    }

    /// Whether a timeline's series is of where a row's sources disagree.
    pub fn is_several_states(&self) -> bool {
        self.y == NO_COLUMN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Option<u32> = Some(0);
    const B: Option<u32> = Some(1);

    fn source(readings: &[(i64, Option<u32>)], gap: i64) -> Recorded {
        let readings: Vec<Reading> = readings.iter().map(|&(t, s)| (t, t, s)).collect();
        recorded(&readings, usual_interval(&readings).unwrap_or(1), gap)
    }

    #[test]
    fn a_state_lasts_until_the_next_reading_but_not_over_a_gap() {
        let one = source(
            &[(0, A), (1, A), (2, B), (4, B), (10, B), (11, None), (12, A)],
            2,
        );
        // B at 4 lasts the usual minute and not until 10; the blank at 11
        // ends B, and the last reading lasts a minute too.
        assert_eq!(one.spells, [(0, 2, 0), (2, 5, 1), (10, 11, 1), (12, 13, 0)]);
        assert_eq!((one.from, one.to), (0, 13));
        // With a longer silence allowed, B lasts through it.
        let one = source(&[(0, A), (1, A), (2, B), (4, B), (10, B)], 6);
        assert_eq!(one.spells, [(0, 2, 0), (2, 11, 1)]);
        // A gap set shorter than the usual interval: no reading outlasts it.
        let one = source(&[(0, A), (10, A), (20, A)], 4);
        assert_eq!(one.spells, [(0, 4, 0), (10, 14, 0), (20, 24, 0)]);
    }

    #[test]
    fn sources_that_disagree_are_told() {
        let a = source(&[(0, A), (1, A), (2, A), (3, A)], 2);
        let b = source(&[(1, A), (2, B), (3, B), (4, B), (5, B)], 2);
        assert_eq!(
            together(&[a, b]),
            [
                (0, 2, A, true),
                (2, 4, None, true),
                // The first had stopped recording by then: it is not silent.
                (4, 6, B, true),
            ]
        );
    }

    #[test]
    fn a_silence_shows_beside_a_source_that_goes_on() {
        let gappy = source(&[(0, A), (1, A), (2, A), (7, A), (8, A)], 2);
        let steady = source(&(0..9).map(|t| (t, A)).collect::<Vec<_>>(), 2);
        assert_eq!(
            together(&[gappy, steady]),
            [(0, 3, A, true), (3, 7, A, false), (7, 9, A, true)]
        );
        // A blank state is as good as silence.
        let blank = source(&[(0, A), (1, None), (2, A)], 2);
        let steady = source(&[(0, B), (1, B), (2, B)], 2);
        assert_eq!(
            together(&[blank, steady]),
            [(0, 1, None, true), (1, 2, B, false), (2, 3, None, true)]
        );
    }

    #[test]
    fn two_states_at_one_time_are_both_told() {
        let torn = source(&[(0, A), (1, A), (1, B), (2, B), (3, B)], 2);
        assert_eq!(
            together(&[torn]),
            [(0, 1, A, true), (1, 2, None, true), (2, 4, B, true)]
        );
    }

    #[test]
    fn the_hour_the_clocks_repeat_is_told_where_it_differs() {
        // Readings half an hour apart, in minutes; the clock goes back an
        // hour after the fourth.
        let real = [0, 30, 60, 90, 120, 150, 180];
        let shown = [0, 30, 60, 90, 60, 90, 120];
        let states = [A, A, A, B, A, A, A];
        let readings: Vec<Reading> = (0..7).map(|i| (real[i], shown[i], states[i])).collect();
        let source = recorded(&readings, 30, 60);
        assert_eq!(
            together(&[source]),
            [(0, 90, A, true), (90, 120, None, true), (120, 150, A, true)]
        );
    }
}

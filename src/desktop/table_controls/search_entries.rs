//! The left sidebar's sections, for the search of actions: what each is for,
//! in the words that people may look for.
use super::Section;
use crate::desktop::Desktop;

/// A section of the left sidebar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::desktop) struct TableSection(Section);

impl TableSection {
    pub(in crate::desktop) fn label(self) -> &'static str {
        Section::TABS[Section::TABS
            .iter()
            .position(|tab| tab.0 == self.0)
            .expect("every section is listed")]
        .1
    }
}

/// What can be looked for, the section it is in, and other words for it. An
/// empty name is the section itself.
const ENTRIES: [(&str, Section, &str); 25] = [
    ("", Section::Columns, "show hide choose reorder move select"),
    ("", Section::AddColumn, "new empty"),
    (
        "",
        Section::MapValues,
        "recode replace conditions if set fix",
    ),
    (
        "",
        Section::CalculateValues,
        "formula expression compute ratio difference units",
    ),
    ("", Section::CastValues, "convert type number text datetime"),
    ("", Section::WindowValues, "rolling window"),
    (
        "Running mean",
        Section::WindowValues,
        "rolling moving average smooth median sum",
    ),
    (
        "Change from the previous reading",
        Section::WindowValues,
        "difference rate lag delta",
    ),
    (
        "Running total",
        Section::WindowValues,
        "cumulative sum integral dose",
    ),
    ("", Section::JoinTable, "merge csv lookup key household"),
    ("", Section::LinkDataset, "another project survey"),
    (
        "",
        Section::MatchReadings,
        "nearest outdoor ambient reference monitor sensor time",
    ),
    (
        "",
        Section::Aggregate,
        "group by summarise summary statistics count",
    ),
    (
        "Hourly or daily means",
        Section::Aggregate,
        "time bins windows average median maximum 24-hour",
    ),
    (
        "Percentiles",
        Section::Aggregate,
        "quantiles 95th median quartiles",
    ),
    (
        "Confidence intervals",
        Section::Aggregate,
        "ci standard error deviation geometric mean gsd",
    ),
    (
        "Time above a level",
        Section::Aggregate,
        "threshold exceedance guideline percent",
    ),
    (
        "One row for each event",
        Section::Aggregate,
        "cooking events peaks episodes duration",
    ),
    (
        "Incomplete windows",
        Section::Aggregate,
        "completeness screen coverage missing data",
    ),
    (
        "",
        Section::Filters,
        "keep remove exclude rows where subset",
    ),
    ("", Section::Sort, "order ascending descending"),
    ("", Section::Highlights, "colour cells rule mark"),
    ("", Section::Info, "note description text"),
    ("", Section::Assistant, "ai chat model suggest steps"),
    (
        "",
        Section::History,
        "steps undo redo insert remove export import recipe",
    ),
];

/// Each entry: its name, its section, and other words for it.
pub(in crate::desktop) fn entries(
) -> impl Iterator<Item = (&'static str, TableSection, &'static str)> {
    ENTRIES.into_iter().map(|(name, section, words)| {
        let section = TableSection(section);
        let name = if name.is_empty() {
            section.label()
        } else {
            name
        };
        (name, section, words)
    })
}

impl Desktop {
    /// Open a section found by the search, in the left sidebar.
    pub(in crate::desktop) fn go_to_table_section(&mut self, section: TableSection) {
        self.open_section(section.0);
    }

    pub(in crate::desktop) fn show_new_view_dialog(&mut self) {
        self.open.table_controls.dialog = Some(super::ViewDialog::New);
    }

    /// Open a saved view as a tab.
    pub(in crate::desktop) fn load_saved_view(&mut self, name: &str) {
        let Some(doc) = &mut self.open.document else {
            return;
        };
        match doc.load_view(name) {
            Ok(_) => {
                self.activate_view();
                self.status = format!("Loaded view “{name}”.");
            }
            Err(error) => self.show_error(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_can_be_found_by_its_name() {
        for (section, label, _) in Section::TABS {
            let found = entries().any(|(name, at, _)| name == label && at.0 == section);
            assert!(found, "{label}");
        }
    }
}

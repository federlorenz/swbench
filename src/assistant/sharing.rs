//! A project's shared filters, as an assistant knows them: which are in use,
//! and the datasets that another could go on. It may propose to add or
//! remove some, which the user decides on apart from a view's steps, as they
//! are for every dataset linked.
use super::{kind_name, DESCRIBED_COLUMNS};
use crate::{
    dataset::FieldKind,
    linked::{
        linkable,
        shared::{shared, Restriction},
    },
    table_view::OwnedFilter,
};
use anyhow::{anyhow, bail, ensure, Context, Result};
use schemars::JsonSchema;
use serde::Deserialize;
use std::{collections::BTreeSet, path::PathBuf};

const ADD: &str = "filter_all";
const REMOVE: &str = "remove_shared_filter";

/// The shared filters of the project that a view's dataset is in.
#[derive(Clone, Debug, Default)]
pub struct SharingOffer {
    /// Whether the project's links are on; else its filters are paused.
    pub on: bool,
    /// The datasets that a filter can go on, with their files: the view's
    /// own first, then those linked to it.
    pub datasets: Vec<(String, PathBuf)>,
    /// Those whose links to it are in the way, and why.
    pub hindered: Vec<(String, String)>,
    /// The filters in use, each with its dataset.
    pub filters: Vec<(String, OwnedFilter)>,
    pub here: Here,
}

/// What the filters in use do to the view's own dataset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Here {
    #[default]
    Unknown,
    /// None of them is on a dataset linked to it.
    Apart,
    /// They can't be applied to it, so it shows all its rows.
    NotApplied,
    Kept {
        shown: usize,
        rows: usize,
    },
}

/// A change to the shared filters that a reply proposes.
#[derive(Clone, Debug, PartialEq)]
pub enum SharedChange {
    Add {
        dataset: String,
        filter: OwnedFilter,
    },
    Remove {
        dataset: String,
        filter: OwnedFilter,
    },
}

impl SharedChange {
    pub fn label(&self) -> String {
        match self {
            Self::Add { dataset, filter } => format!("Filter by {dataset}: {}", filter.label()),
            Self::Remove { dataset, filter } => {
                format!("Remove the filter by {dataset}: {}", filter.label())
            }
        }
    }
}

/// Filter all the linked datasets of the project at once, by a column of one
/// of those under "Shared filters". It is not a step of the view: the user
/// decides on it separately, and it is applied before the view's steps.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FilterAll {
    /// The dataset with the column, exactly as listed.
    dataset: String,
    filter: OwnedFilter,
}

/// Remove one of the shared filters in use from all datasets.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemoveSharedFilter {
    /// Its number under "Shared filters".
    number: usize,
}

const ABOUT: &str = "\n# Shared filters\n\n\
     A shared filter is on one of the project's datasets, and also leaves out the rows of the \
     datasets linked to it that belong to none of the rows kept. It is for all their views, \
     before a view's own steps.\n";

/// The part of a prompt on the filters in use; empty if there are none.
pub(super) fn in_use(filters: &[(String, OwnedFilter)]) -> String {
    let mut text = String::new();
    for (index, (dataset, filter)) in filters.iter().enumerate() {
        if index == 0 {
            text.push_str(&format!("{ABOUT}In use now:\n"));
        }
        text.push_str(&format!("{}. {dataset}: {}\n", index + 1, filter.label()));
    }
    text
}

/// The shared filters, with the columns that others could be on.
#[derive(Clone, Debug)]
pub(super) struct Sharing {
    offer: SharingOffer,
    /// The columns of each dataset, in the offer's order.
    columns: Vec<Vec<(String, FieldKind)>>,
    /// Whether an assistant may propose changes: only where the user sees
    /// them first.
    proposes: bool,
    /// Whether it could if the project's links were on.
    paused: bool,
}

impl Sharing {
    /// A dataset that can't be read is left out.
    pub(super) fn read(offer: &SharingOffer, proposes: bool) -> Self {
        let mut offer = offer.clone();
        let mut columns = Vec::new();
        let paused = proposes && !offer.on;
        let proposes = proposes && offer.on;
        if proposes {
            offer.datasets.retain(|(_, file)| {
                let read = linkable(file, None);
                read.map(|read| columns.push(read.columns)).is_ok()
            });
        }
        Self {
            offer,
            columns,
            proposes,
            paused,
        }
    }

    pub(super) fn add_to_format(&self, format: &mut serde_json::Value) {
        if self.proposes {
            super::add_operation::<FilterAll>(format, ADD);
            super::add_operation::<RemoveSharedFilter>(format, REMOVE);
        }
    }

    /// The part of the prompt. `described` are the datasets whose columns it
    /// lists already, and `table` the columns of the view's table.
    pub(super) fn section(
        &self,
        described: &[&str],
        table: &[String],
        mentions: impl Fn(&[String]) -> BTreeSet<String>,
    ) -> String {
        let offer = &self.offer;
        if self.paused {
            return "\n# Shared filters\n\n\
                 The project's links are off, so no filter can be shared between its datasets. \
                 If the request is about all of them, say that the user can turn links on with \
                 the \"Links off\" button at the top.\n"
                .to_owned();
        }
        if !self.proposes && (offer.filters.is_empty() || !offer.on) {
            return String::new();
        }
        let mut text = in_use(&offer.filters);
        if offer.filters.is_empty() {
            text = format!("{ABOUT}None are in use.\n");
        } else {
            text.push_str(&match offer.here {
                Here::Unknown => String::new(),
                Here::Apart => "They are not for this view's dataset, which isn't linked to \
                                theirs.\n"
                    .to_owned(),
                Here::NotApplied => {
                    "They can't be applied to this view's dataset yet, so it shows all its \
                     rows.\n"
                        .to_owned()
                }
                Here::Kept { shown, rows } => format!(
                    "They keep {shown} of the {rows} rows of this view's dataset, so what the \
                     view shows is about that part: tell the user so.\n"
                ),
            });
        }
        if !self.proposes {
            return text;
        }
        text.push_str(
            "\nPropose a filter_all step only if the request is about all the datasets, such as \
             \"everywhere\" or \"in the whole project\". For this view alone, filter with an \
             add_filter step, after a use_link step if the column is another dataset's. To \
             replace a filter in use, also remove it with a remove_shared_filter step: a row \
             has to pass them all. Write values exactly as the data has them; if you don't know \
             how, ask the user.\n\
             \nThe datasets that a shared filter can go on:\n",
        );
        for (index, ((name, _), columns)) in offer.datasets.iter().zip(&self.columns).enumerate() {
            let own = index == 0;
            if !own && described.contains(&name.as_str()) {
                text.push_str(&format!("- {name}: its columns are listed above.\n"));
                continue;
            }
            let mut listed = columns.clone();
            text.push_str(&format!("- {name}"));
            if own {
                listed.retain(|(column, _)| !table.contains(column));
                text.push_str(
                    ", this view's dataset: the table's columns above, except those that its \
                     steps made",
                );
                if listed.is_empty() {
                    text.push_str(".\n");
                    continue;
                }
                text.push_str("; also");
            }
            let names: Vec<_> = listed.iter().map(|(column, _)| column.clone()).collect();
            let mentioned = mentions(&names);
            let few = listed.len() <= DESCRIBED_COLUMNS;
            let listed: Vec<_> = listed
                .iter()
                .map(|(column, kind)| match few || mentioned.contains(column) {
                    true => format!("`{column}` ({})", kind_name(*kind)),
                    false => format!("`{column}`"),
                })
                .collect();
            let start = if own { "" } else { ":" };
            text.push_str(&format!("{start} {}\n", listed.join(", ")));
        }
        for (name, why) in &offer.hindered {
            text.push_str(&format!("- {name}: not yet, as {why}.\n"));
        }
        text
    }

    /// A change that a reply proposes, or None if it is something else.
    pub(super) fn change(&self, given: &serde_json::Value) -> Option<Result<SharedChange>> {
        let mut object = given.as_object()?.clone();
        let operation = object.remove("operation")?;
        let operation = operation.as_str()?;
        if operation != ADD && operation != REMOVE {
            return None;
        }
        let given = serde_json::Value::Object(object);
        Some(match operation {
            ADD => serde_json::from_value(given)
                .map_err(Into::into)
                .and_then(|add| self.add(add)),
            _ => serde_json::from_value(given)
                .map_err(Into::into)
                .and_then(|remove| self.remove(remove)),
        })
    }

    fn allowed(&self) -> Result<()> {
        if !self.offer.on {
            bail!("shared filters are paused while the project's links are off");
        }
        ensure!(
            self.proposes,
            "shared filters are for the user to change here: leave the step out"
        );
        Ok(())
    }

    fn add(&self, add: FilterAll) -> Result<SharedChange> {
        self.allowed()?;
        let FilterAll { dataset, filter } = add;
        let mut datasets = self.offer.datasets.iter().zip(&self.columns);
        let (_, columns) = datasets
            .find(|((name, _), _)| *name == dataset)
            .with_context(|| {
                let names: Vec<_> = self.offer.datasets.iter().map(|(name, _)| name).collect();
                format!("no shared filter can go on {dataset:?}; one can on {names:?}")
            })?;
        ensure!(
            columns.iter().any(|(name, _)| *name == filter.field),
            "{dataset} has no column {:?} of its own",
            filter.field
        );
        ensure!(
            !self
                .offer
                .filters
                .contains(&(dataset.clone(), filter.clone())),
            "the filter by {dataset} is in use already: {}",
            filter.label()
        );
        Ok(SharedChange::Add { dataset, filter })
    }

    fn remove(&self, remove: RemoveSharedFilter) -> Result<SharedChange> {
        self.allowed()?;
        let index = remove.number.checked_sub(1);
        let (dataset, filter) = index
            .and_then(|index| self.offer.filters.get(index))
            .with_context(|| format!("there is no shared filter {}", remove.number))?
            .clone();
        Ok(SharedChange::Remove { dataset, filter })
    }

    /// See [`super::links::AssistantLinks::count_shared`].
    pub(super) fn count(&self, change: &SharedChange) -> Result<Option<String>> {
        let SharedChange::Add { dataset, filter } = change else {
            return Ok(None);
        };
        let mut datasets = self.offer.datasets.iter();
        let (_, file) = datasets
            .find(|(name, _)| name == dataset)
            .with_context(|| format!("There is no dataset {dataset}"))?;
        let by = Restriction {
            file: file.clone(),
            filters: vec![filter.clone()],
            way: Vec::new(),
        };
        // Only the reason: what is around it names a file of the user's.
        let kept = shared(file, &[by], false).map_err(|error| {
            let reason = error.root_cause().to_string();
            anyhow!("The filter by {dataset} does not fit: {reason}")
        })?;
        ensure!(
            kept.shown > 0,
            "The filter by {dataset} keeps no rows ({}). Values must be written exactly as the \
             data has them, capitals included.",
            filter.label()
        );
        Ok(Some(format!(
            "It keeps {} of the {} rows of {dataset}, and what belongs to them elsewhere.",
            kept.shown, kept.rows
        )))
    }
}

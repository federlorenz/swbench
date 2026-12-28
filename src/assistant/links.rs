//! A project's links, as an assistant can use them: it is told which other
//! datasets a view's rows match and what columns they have, and asks for
//! some of the columns by the link's name. The rule for matching stays the
//! project's; an assistant neither makes one nor names a file.
use super::{
    kind_name,
    sharing::{SharedChange, Sharing, SharingOffer},
};
use crate::{
    dataset::FieldKind,
    linked::{
        self, brought_kind, linkable, shared::Hop, through::along, DatasetLink, LinkColumn,
        LinkPair, LinkRule, LinkSummary, Several,
    },
    projects::ProjectLink,
    table_view::{ColumnEdit, TableEdit},
};
use anyhow::{bail, ensure, Context, Result};
use schemars::JsonSchema;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// The operation of the step that uses a link, in a reply. The app makes an
/// ordinary link step of it.
const OPERATION: &str = "use_link";

/// What a project offers a view of one of its datasets.
#[derive(Clone, Debug, Default)]
pub struct Offers {
    /// The links of the dataset itself: what to call each, the other
    /// dataset's file, and the rule from this dataset's side.
    pub links: Vec<(String, PathBuf, ProjectLink)>,
    /// The datasets that are linked to it through others.
    pub further: Vec<Further>,
    /// Those that can't be used yet, and why, for the assistant to say.
    pub unsettled: Vec<(String, String)>,
    /// The project's shared filters, if it has links.
    pub sharing: Option<SharingOffer>,
}

/// A dataset linked through others, and the way there.
#[derive(Clone, Debug)]
pub struct Further {
    pub dataset: String,
    pub file: PathBuf,
    /// From the view's dataset to this one.
    pub way: Vec<Hop>,
}

impl Further {
    /// The datasets between the two.
    fn through(&self) -> Vec<String> {
        let between = &self.way[..self.way.len().saturating_sub(1)];
        between
            .iter()
            .map(|hop| match hop.forward {
                true => hop.link.rule.to.clone(),
                false => hop.link.rule.from.clone(),
            })
            .collect()
    }
}

/// The links of a project that a view can use, for an assistant.
#[derive(Clone, Debug, Default)]
pub struct AssistantLinks {
    links: Vec<AssistantLink>,
    /// The datasets that can't be used yet, and why.
    unsettled: Vec<(String, String)>,
    sharing: Option<Sharing>,
    /// Whether an assistant may propose what to do with a row that matches
    /// several where the link leaves it open. Only where the user sees its
    /// steps before they are applied, as the choice is theirs.
    proposes_several: bool,
}

#[derive(Clone, Debug)]
struct AssistantLink {
    /// What to call it, and the other dataset.
    name: String,
    to: String,
    /// The datasets it goes through.
    through: Vec<String>,
    /// The step it makes, with no columns yet.
    rule: DatasetLink,
    columns: Vec<(String, FieldKind)>,
}

/// Bring columns into the table from another dataset of the project, by one
/// of the links under "Linked datasets", which says which of its rows
/// matches each of the table's. Rows without a match get blanks. The steps
/// after it can use the new columns.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UseLink {
    /// The link's name, exactly as listed.
    link: String,
    /// The columns to bring in, at least one.
    columns: Vec<UseColumn>,
    /// What to do with a row that matches several of the other dataset's.
    /// Only for a link that leaves it open; leave it out for the others.
    #[serde(default)]
    several: Option<Several>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UseColumn {
    /// The column's name in the other dataset, exactly as listed.
    column: String,
    /// Its name in this table, unlike any other column's; the same name if
    /// left out.
    #[serde(default)]
    name: Option<String>,
    /// How several matches make one value: only where matches are
    /// summarised.
    #[serde(default)]
    summary: Option<LinkSummary>,
}

impl AssistantLinks {
    /// The links in `offers` to a view of the dataset of `workspace`. One
    /// whose dataset cannot be read is left out.
    pub fn read(workspace: &Path, offers: &Offers, proposes_several: bool) -> Self {
        let mut links: Vec<_> = offers
            .links
            .iter()
            .filter_map(|(name, path, rule)| {
                let dataset = linked::reference(workspace, path).ok()?;
                Some(AssistantLink {
                    name: name.clone(),
                    to: rule.to.clone(),
                    through: Vec::new(),
                    rule: rule.with_columns(dataset, Vec::new()),
                    columns: linkable(path, rule.view.as_deref()).ok()?.columns,
                })
            })
            .collect();
        let mut unsettled = offers.unsettled.clone();
        for further in &offers.further {
            let rule = along(&further.way, Vec::new(), Several::Stop, |file| {
                linked::reference(workspace, file)
            });
            let (rule, columns) = match (rule, linkable(&further.file, None)) {
                (Ok(rule), Ok(linkable)) => (rule, linkable.columns),
                (Err(error), _) => {
                    unsettled.push((further.dataset.clone(), format!("{error:#}")));
                    continue;
                }
                (_, Err(_)) => continue,
            };
            let through = further.through();
            links.push(AssistantLink {
                name: format!("{}, through {}", further.dataset, through.join(" and ")),
                to: further.dataset.clone(),
                through,
                rule,
                columns,
            });
        }
        Self {
            links,
            unsettled,
            sharing: (offers.sharing.as_ref()).map(|offer| Sharing::read(offer, proposes_several)),
            proposes_several,
        }
    }

    /// Whether there are no links to use.
    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    /// Add the steps that the project makes possible to a reply's format.
    pub(super) fn add_to_format(&self, format: &mut serde_json::Value) {
        if !self.is_empty() {
            super::add_operation::<UseLink>(format, OPERATION);
        }
        if let Some(sharing) = &self.sharing {
            sharing.add_to_format(format);
        }
    }

    /// The shared filters, for the prompt; `table` has the table's columns.
    pub(super) fn sharing_section(
        &self,
        table: &[String],
        mentions: impl Fn(&[String]) -> BTreeSet<String>,
    ) -> String {
        let whole = self.links.iter().filter(|link| link.rule.view.is_none());
        let described: Vec<_> = whole.map(|link| link.to.as_str()).collect();
        self.sharing.as_ref().map_or(String::new(), |sharing| {
            sharing.section(&described, table, mentions)
        })
    }

    /// A change to the shared filters that a reply proposes, or None if the
    /// step is something else.
    pub(super) fn change(&self, given: &serde_json::Value) -> Option<Result<SharedChange>> {
        match &self.sharing {
            Some(sharing) => sharing.change(given),
            None => None,
        }
    }

    /// How many rows each new shared filter keeps of its own dataset, in
    /// words, or why one can't be used: it does not fit, or keeps none.
    /// Reads the data, so not for the thread that draws.
    pub fn count_shared(&self, changes: &[SharedChange]) -> Result<Vec<Option<String>>> {
        let count = |change| match &self.sharing {
            Some(sharing) => sharing.count(change),
            None => Ok(None),
        };
        changes.iter().map(count).collect()
    }

    /// A link's name, which rows match, and what of a row that matches
    /// several.
    fn described(&self, link: &AssistantLink) -> String {
        let several = match &link.rule.several {
            Several::Summarise => {
                "Several matches are summarised: give each column a summary.".to_owned()
            }
            Several::First { by } => {
                format!("Of several matches, the one with the lowest `{by}` is taken.")
            }
            Several::Last { by } => {
                format!("Of several matches, the one with the highest `{by}` is taken.")
            }
            Several::Smallest { of } => {
                format!("Of several matches, the one with the smallest `{of}` is taken.")
            }
            Several::Repeat => "A row that matches several is repeated for each, so the table \
                                gets longer."
                .to_owned(),
            Several::Stop if self.proposes_several => {
                "What to do with a row that matches several is open: if some can, give \
                 \"several\", which the user will be asked to agree to; without it the link \
                 stops at such a row."
                    .to_owned()
            }
            Several::Stop => "What to do with a row that matches several is for the user to \
                              decide: leave out \"several\" and summaries."
                .to_owned(),
        };
        format!("\"{}\": {}. {several}", link.name, link.matches())
    }

    /// The links alone, for a plan that describes the other datasets
    /// themselves; only a linked view has its columns listed.
    pub(super) fn listed(&self) -> String {
        let mut text = String::new();
        for link in &self.links {
            // That it stops at several is said once, for all the links.
            text.push_str(&match link.rule.several {
                Several::Stop => format!("- \"{}\": {}.", link.name, link.matches()),
                _ => format!("- {}", self.described(link)),
            });
            if link.rule.view.is_some() {
                let columns = link.columns.iter().map(|(name, _)| format!("`{name}`"));
                let columns: Vec<_> = columns.collect();
                text.push_str(&format!(" Its columns: {}.", columns.join(", ")));
            }
            text.push('\n');
        }
        for (dataset, why) in &self.unsettled {
            text.push_str(&format!("- {dataset} can't be used yet: {why}\n"));
        }
        text
    }

    /// The other datasets and their columns, for the prompt. Those with many
    /// columns have only the ones that `mentions` picks described.
    pub(super) fn section(&self, mentions: impl Fn(&[String]) -> BTreeSet<String>) -> String {
        let mut text = String::new();
        if self.is_empty() {
            return text;
        }
        text.push_str(
            "\n# Linked datasets\n\n\
             The project has other datasets whose columns can be brought into the table by \
             these links, with a use_link step.\n",
        );
        for link in &self.links {
            text.push_str(&format!("\nLink {}\n", self.described(link)));
            let names: Vec<String> = link.columns.iter().map(|(name, _)| name.clone()).collect();
            let mentioned = mentions(&names);
            let described =
                |name: &String| names.len() <= super::DESCRIBED_COLUMNS || mentioned.contains(name);
            text.push_str(&format!("Its columns ({}):\n", names.len()));
            for (name, kind) in link.columns.iter().filter(|(name, _)| described(name)) {
                text.push_str(&format!("- `{name}`: {}\n", kind_name(*kind)));
            }
            let others: Vec<_> = names
                .iter()
                .filter(|name| !described(name))
                .map(|name| format!("`{name}`"))
                .collect();
            if !others.is_empty() {
                text.push_str(&format!(
                    "Other columns, by name only: {}\n",
                    others.join(", ")
                ));
            }
        }
        if !self.unsettled.is_empty() {
            text.push_str(
                "\nThese datasets are linked too, but can't be used yet. If the request needs \
                 one, leave out the steps that do and say why in the explanation:\n",
            );
            for (dataset, why) in &self.unsettled {
                text.push_str(&format!("- {dataset}: {why}\n"));
            }
        }
        text
    }

    /// A step of a reply, or None if it does not use a link.
    pub(super) fn step(&self, given: &serde_json::Value) -> Option<Result<TableEdit>> {
        let object = given.as_object()?;
        if object.get("operation")?.as_str()? != OPERATION {
            return None;
        }
        let mut object = object.clone();
        object.remove("operation");
        Some(
            serde_json::from_value(serde_json::Value::Object(object))
                .map_err(Into::into)
                .and_then(|step| self.link(step)),
        )
    }

    fn link(&self, step: UseLink) -> Result<TableEdit> {
        let link = self
            .links
            .iter()
            .find(|link| link.name == step.link)
            .with_context(|| {
                let names: Vec<_> = self
                    .links
                    .iter()
                    .map(|link| format!("{:?}", link.name))
                    .collect();
                if names.is_empty() {
                    "there are no links to use: this view's dataset has none in an open project"
                        .to_owned()
                } else {
                    format!(
                        "there is no link {:?}; there are {}",
                        step.link,
                        names.join(", ")
                    )
                }
            })?;
        let other = &link.to;
        let kind_of = |name: &str| {
            let mut columns = link.columns.iter();
            columns
                .find(|(column, _)| column == name)
                .map(|(_, kind)| *kind)
                .with_context(|| format!("{other} has no column {name:?}"))
        };
        let several = match (&link.rule.several, step.several) {
            (Several::Stop, None | Some(Several::Stop)) => {
                ensure!(
                    step.columns.iter().all(|column| column.summary.is_none()),
                    "a summary is only for matches that are summarised, and the link {:?} does \
                     not summarise them",
                    link.name
                );
                Several::Stop
            }
            (Several::Stop, Some(several)) => {
                ensure!(
                    self.proposes_several,
                    "what to do with a row that matches several is for the user to decide: \
                     leave out \"several\" and summaries"
                );
                if let Several::First { by } | Several::Last { by } = &several {
                    kind_of(by)?;
                }
                if let Several::Smallest { of } = &several {
                    ensure!(
                        link.through.is_empty(),
                        "a formula can't decide between matches through other datasets: take \
                         the first or last by a column, or summarise them"
                    );
                    let names = crate::query::link_formula::names(of)?;
                    names
                        .other
                        .iter()
                        .try_for_each(|name| kind_of(name).map(|_| ()))?;
                }
                several
            }
            (said, None) => said.clone(),
            (said, Some(several)) if *said == several => several,
            _ => bail!(
                "the link {:?} already says what to do with several matches: leave out \
                 \"several\"",
                link.name
            ),
        };
        let columns = step
            .columns
            .into_iter()
            .map(|column| {
                let kind = kind_of(&column.column)?;
                let summary = match (&several, column.summary) {
                    (Several::Summarise, None) => {
                        bail!("give {:?} a summary", column.column)
                    }
                    (Several::Summarise, summary) => summary,
                    // The matches make one value already.
                    _ => None,
                };
                Ok(LinkColumn {
                    kind: brought_kind(kind, summary)
                        .with_context(|| format!("the column {:?}", column.column))?,
                    name: column.name.unwrap_or_else(|| column.column.clone()),
                    column: column.column,
                    summary,
                })
            })
            .collect::<Result<_>>()?;
        Ok(TableEdit::ColumnValues {
            edit: ColumnEdit::Link {
                link: Box::new(DatasetLink {
                    joined: !link.through.is_empty() && several == Several::Repeat,
                    several,
                    columns,
                    ..link.rule.clone()
                }),
            },
        })
    }
}

impl AssistantLink {
    /// Which rows of the other dataset match, in words.
    fn matches(&self) -> String {
        let rule = &self.rule;
        if self.through.is_empty() {
            let there = match &rule.view {
                Some(view) => format!("the view \"{view}\" of {}", self.to),
                None => self.to.clone(),
            };
            let matched = matched(&rule.pairs, rule.condition.as_deref(), None);
            return format!("a row of {there} matches where {matched}");
        }
        let mut before = None;
        let mut hops = Vec::new();
        let names = self.through.iter().chain([&self.to]);
        for (hop, name) in rule.through.iter().zip(names) {
            let matched = matched(&hop.pairs, hop.condition.as_deref(), before);
            let one = match &hop.several {
                Several::First { by } => format!(", the one with the lowest `{by}` of several"),
                Several::Last { by } => format!(", the one with the highest `{by}` of several"),
                Several::Smallest { of } => {
                    format!(", the one with the smallest `{of}` of several")
                }
                Several::Stop | Several::Summarise | Several::Repeat => String::new(),
            };
            hops.push(format!("a row of {name} matches where {matched}{one}"));
            before = Some(name);
        }
        format!(
            "{}. The matches are the rows of {} reached at the end, each counted once",
            hops.join("; from there, "),
            self.to
        )
    }
}

/// When a row matches one of this table, or of the dataset `before` it on
/// the way.
fn matched(pairs: &[LinkPair], condition: Option<&str>, before: Option<&String>) -> String {
    let row = match before {
        Some(before) => format!("the row of {before}"),
        None => "this table's row".to_owned(),
    };
    let pairs = pairs.iter().map(|pair| {
        let within = match pair.within {
            Some(within) if pair.rule != LinkRule::Equal => {
                format!(", within {within} (milliseconds for times)")
            }
            _ => String::new(),
        };
        let column = match before {
            Some(before) => format!("the `{}` of {before}", pair.column),
            None => format!("this table's `{}`", pair.column),
        };
        format!(
            "its `{}` {} {column}{within}",
            pair.other,
            pair.rule.label()
        )
    });
    let condition = condition
        .map(|condition| format!("this formula is true, `this` being {row}: `{condition}`"));
    pairs.chain(condition).collect::<Vec<_>>().join(" and ")
}

/// What a link step does with a row that matches several, for the user to
/// see before applying it. None for any other step.
pub fn several_in_words(step: &TableEdit) -> Option<String> {
    let link = step.link()?;
    let once = if link.once {
        " It also stops if two rows match the same one."
    } else {
        ""
    };
    let several = match &link.several {
        Several::Stop => "It stops if a row matches several.".into(),
        Several::First { by } => {
            format!("Of several matches, it takes the one with the lowest {by}.")
        }
        Several::Last { by } => {
            format!("Of several matches, it takes the one with the highest {by}.")
        }
        Several::Smallest { of } => {
            format!("Of several matches, it takes the one with the smallest {of}.")
        }
        Several::Repeat => {
            "It repeats a row that matches several, once for each: the table gets longer.".into()
        }
        Several::Summarise => {
            let columns: Vec<_> = link
                .columns
                .iter()
                .filter_map(|column| {
                    let summary = column.summary?.label().to_lowercase();
                    Some(format!("{} ({summary})", column.name))
                })
                .collect();
            format!("It summarises several matches: {}.", columns.join(", "))
        }
    };
    Some(several + once)
}

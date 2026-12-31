# Exports and saving

## Saving your work

- **Dataset → Save dataset** writes one `.swb` file holding the imported readings, the metadata, your edits and your saved views and figures. It opens on any computer with **Dataset → Open dataset**, without the original logfiles or the cache.
- **Save view as…** keeps a view's steps in the dataset, under a name; **Save tab** keeps it under its tab name. Save the dataset to keep them on disk.
- **Dataset → Merge datasets…** joins saved datasets into one, such as two field campaigns. A metadata column's type applies to the whole result.
- **Dataset → Close dataset** closes the one shown.
- A project writes each change to its links, filters and list of datasets as you make it, but not its datasets, which you save as any other. To send a project, see **Sharing a project** under **Projects**.

The app asks before closing a dataset with unsaved changes. Quitting asks about each open dataset that has some.

## Exporting tables

The **Export table as CSV or Parquet…** icon at the top of the left sidebar asks for the file's name and folder, suggesting the view's name, and writes the current view as CSV, or as Parquet when the name ends in `.parquet`. **Tools → Export table…** does the same with a path you type. Both write the view as filtered, calculated and aggregated:

- Datetimes are written in the view's **Table time**.
- In CSV, durations are written as hours past 24, such as `26:15:00`, which spreadsheets and pandas read.
- Large tables are written in the background, with **Activity** showing progress.

**Parquet** keeps each column's type, so Python and R read it without parsing: numbers, whole numbers, text, true/false, datetimes (milliseconds, on the table's clock, without a time zone) and durations (milliseconds). It is also much smaller and faster to read than CSV for large tables. Read it with `pandas.read_parquet("table.parquet")`, `polars.read_parquet(…)` or R's `arrow::read_parquet(…)`.

To analyse further in R or Python, export the aggregated view rather than every reading, or use Parquet when you need them all.

> In a project with **Links on**, a view's table, plot and figures are exported with only the rows its shared filters keep. The export's record names them; the exported file itself does not. Turn to **Links off** first to export all rows.

## Exporting plots and figures

- **Export** in a plot's right sidebar saves it as applied: **PNG…** at the DPI set under **Size and export** (recorded in the file), **SVG…** at the canvas size, for editing in a drawing program, or **PDF…** at the canvas size, for a journal or a report. Text in an SVG is set in the chosen font, which the viewer needs installed; a PDF holds its fonts, so it looks the same on any computer, and its text can be selected.
- A combined figure exports the same way from its own **Export** section, once it has finished drawing.
- A map's background image and credit go into every format: in an SVG or PDF, the image is embedded once as a picture beneath the drawing.
- Saved views can also be drawn without opening the app: `swbench render dataset.swb "View name" figure.png` draws one, and `swbench render-all dataset.swb figures` draws every saved plot and figure into a folder. They come out exactly as **Export** draws them, with each group in the colours it had when the view was saved, so a script can redraw a paper's figures after the data changes.
- **For a journal**, set **Size and export → Size in** to **mm** and type the figure's width: many ask for about 90 mm for one column and 180 mm for two. Then export a PDF, or a PNG at the DPI the journal asks for, up to 600. A text size of 9 pixels is close to 7 points.
- The canvas and text sizes are in pixels at 96 DPI, so a higher DPI gives a larger PNG with the same proportions. A PNG can be at most 8192 pixels a side, so at 600 DPI the canvas can be up to about 1300 pixels (346 mm) wide.
- A scatter of very many points makes a large PDF, about 3 MB for 20,000 see-through points. A PNG is smaller past that, or show the points as density (see **Plot types**), whose PDF stays small.

## The record beside each export

With **Save a record** ticked, as it is at first, each exported plot, figure, table or coverage gets a text file beside it that says how it was made: `figure-record.txt` beside `figure.png`. Keep the two together, so you or a reviewer can still tell months later. This is the start of the one for the demo project's plot of PM2.5 by stove:

```
Steps
  1. Bring in stove from Households
    Matched where hhid equals hhid
    48 of 2,304 rows have no match, so are blank
  2. Aggregate by stove, hhid, round (2,304 → 48 rows)
    mean of pm25
  Times are in UTC
  The table has 48 rows

Plot
  Type: Box
  Categories: stove
  Values: pm25_mean
  ...
  Blank, so not drawn: 1 row in stove
```

It also names the dataset and view, any filters shared from other datasets, the linked datasets, and every source file, each with a short fingerprint of its contents, so you can check later that a file hasn't changed.

- **Before sharing it, read it.** It holds no readings, but file names, filters and info text can name households or people.
- It explains an export but doesn't repeat it. To run the steps again, use **Export steps…** as well.
- The tick box is by the export buttons, and for tables under **Tools → Export table…**. It counts for all exports and is remembered.
- Exporting under the same name again replaces its record. Other files are never replaced: the record then takes a longer name.

## Exporting metadata

**Dataset → Export metadata columns…** writes a CSV with a row per source: identifier, start, end and every metadata column. Edit it and read it back with **Dataset → Import metadata columns…**.

## Exporting and importing steps

**Export steps…** under a view's **History** writes its table and plot steps to a JSON file. **Import steps…** applies them to a new view of the open dataset, such as next month's data or another site's: each step is checked against the dataset's columns, and if one doesn't fit, the steps before it are kept and the status bar says which step and why. Combined figures have their own **Export steps…** and **Import steps…**.

## Exporting and importing views

**Dataset → Export views…** writes several table views to one JSON file, each with its name and its table and plot steps, info text included. Tick the views to export: open views, and saved views that are not open. **Dataset → Import views…** (or **Import steps…** with a views file) opens each view of the file as a new view of the dataset, checking its steps as **Import steps…** does, and then lists what became of each view. A view whose name is taken opens as "Name (2)".

A views file looks like this:

```json
{
  "format": "sensor-workbench-views",
  "version": 1,
  "views": [
    {
      "name": "Mean PM2.5 by site",
      "layout": "simplified",
      "steps": [
        {"operation": "info", "text": "Mean PM2.5 at each site, with its 95% CI."},
        …
      ]
    },
    {
      "name": "Mean PM2.5 by site, mornings",
      "start_from": "Mean PM2.5 by site",
      "steps": [ … ]
    }
  ]
}
```

`layout` is `full` or `simplified`. A view with `start_from` begins with the applied steps of another view, and takes its layout: an earlier view of the file, or else a table view of the dataset, open or saved. This lets a file build on a view made in the app, such as one that joins a table of households, which a file cannot hold. Exported views list all their steps and leave `start_from` out.

> Exports use the settings as applied: press **Apply** first if you have changed a section.

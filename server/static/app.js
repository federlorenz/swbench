// The pages work without this script. It adds the conveniences.
"use strict";

// Times in the reader's own time zone. The server writes them in UTC.
function localTimes(within) {
  for (const time of within.querySelectorAll("time[datetime]")) {
    const options = { dateStyle: "long" };
    if (time.dataset.only !== "date") options.timeStyle = "short";
    time.textContent = new Intl.DateTimeFormat("en-GB", options).format(new Date(time.dateTime));
  }
}
localTimes(document);

// The list follows the search while it is typed.
for (const form of document.querySelectorAll("form[data-live]")) {
  const results = document.getElementById(form.dataset.live);
  let waiting, latest = 0;
  const search = async () => {
    const turn = ++latest;
    const address = form.action + "?" + new URLSearchParams(new FormData(form));
    try {
      const response = await fetch(address);
      if (!response.ok || response.redirected) return location.assign(address);
      const page = new DOMParser().parseFromString(await response.text(), "text/html");
      const found = page.getElementById(results.id);
      if (turn !== latest || !found) return;
      results.replaceChildren(...found.childNodes);
      localTimes(results);
      history.replaceState(null, "", address);
    } catch {
      // Without a connection the list stays as it was, and the button remains.
    }
  };
  form.addEventListener("input", () => {
    clearTimeout(waiting);
    waiting = setTimeout(search, 200);
  });
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    clearTimeout(waiting);
    search();
  });
}

// The label shows what the form holds.
for (const form of document.querySelectorAll("form[data-label]")) {
  const show = () => {
    for (const place of document.querySelectorAll("[data-show]")) {
      const field = form.elements[place.dataset.show];
      if (!field) continue;
      const text = field.selectedOptions ? field.selectedOptions[0]?.text : field.value.trim();
      place.textContent = text || (place.dataset.show === "name" ? "No name yet" : "");
    }
  };
  form.addEventListener("input", show);
  show();
}

for (const button of document.querySelectorAll("[data-print-now]")) {
  button.addEventListener("click", () => print());
}
if (document.querySelector("[data-print]")) {
  // Going back to the page later must not print again.
  history.replaceState(null, "", location.pathname);
  document.fonts.ready.then(() => print());
}

for (const button of document.querySelectorAll("[data-copy]")) {
  const field = document.getElementById(button.dataset.copy);
  button.addEventListener("click", async () => {
    field.select();
    try {
      await navigator.clipboard.writeText(field.value);
      button.textContent = "Copied";
    } catch {
      // A plain http address may not use the clipboard. The link is selected,
      // ready for Ctrl+C.
      button.textContent = "Press Ctrl+C to copy";
    }
  });
}

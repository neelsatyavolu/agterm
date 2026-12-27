const filter = document.querySelector(".cl-filter");
const search = filter.querySelector("input");
const count = filter.querySelector("[role=status]");
const releases = [...document.querySelectorAll(".cl-release")].map(section => ({
  section,
  heading: section.querySelector("header").textContent.toLowerCase(),
  rows: [...section.querySelectorAll("li")].map(row => [row, [...row.children].map(cell => cell.textContent).join(" ").toLowerCase()]),
}));

function update() {
  const query = search.value.toLowerCase().trim();
  const matches = text => query === "pi" ? /\bpi\b/i.test(text) : text.includes(query);
  let total = 0;
  for (const { section, heading, rows } of releases) {
    const all = heading.includes(query);
    let matched = false;
    for (const [row, text] of rows) {
      row.hidden = !all && !matches(text);
      if (!row.hidden) matched = true;
    }
    section.hidden = !matched;
    if (matched) total++;
  }
  count.textContent = !query ? "" : total === 0 ? "No matching releases." : total === 1 ? "1 release" : total + " releases";
}
filter.hidden = false;
search.addEventListener("input", update);
window.addEventListener("pageshow", update);

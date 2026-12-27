const root = document.documentElement;
const links = document.querySelector("#links");
const menu = document.querySelector("#menu");
const appearance = document.querySelector("#appearance");
const systemLight = matchMedia("(prefers-color-scheme: light)");

function updateThemeButton() {
  const light = root.dataset.theme ? root.dataset.theme === "light" : systemLight.matches;
  appearance.querySelector(".sun").style.display = light ? "none" : "";
  appearance.querySelector(".moon").style.display = light ? "" : "none";
  appearance.setAttribute("aria-label", light ? "Switch to dark theme" : "Switch to light theme");
}
appearance.addEventListener("click", () => {
  root.dataset.theme = appearance.querySelector(".sun").style.display === "none" ? "dark" : "light";
  try { localStorage.setItem("agterm-theme", root.dataset.theme); } catch { /* Current page only. */ }
  updateThemeButton();
});
systemLight.addEventListener("change", updateThemeButton);
updateThemeButton();
appearance.hidden = false;

function showMenu(open) {
  links.classList.toggle("open", open);
  menu.setAttribute("aria-expanded", String(open));
}
menu.addEventListener("click", () => showMenu(!links.classList.contains("open")));
links.addEventListener("click", () => showMenu(false));
document.addEventListener("keydown", event => {
  if (event.key === "Escape" && links.classList.contains("open")) {
    showMenu(false);
    menu.focus();
  }
});
menu.hidden = false;
root.classList.add("enhanced");

const controls = document.querySelector(".switch");
for (const button of controls.querySelectorAll("button")) {
  button.addEventListener("click", () => {
    for (const item of controls.querySelectorAll("button")) item.setAttribute("aria-pressed", String(item === button));
    for (const figure of document.querySelectorAll("[data-view]")) figure.hidden = figure.dataset.view !== button.dataset.shot;
  });
}
controls.hidden = false;

const copy = document.querySelector("#copy");
const copied = document.querySelector("#copied");
copy.hidden = !navigator.clipboard;
copy.addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(document.querySelector(".brew code").textContent);
    copied.textContent = "Homebrew command copied.";
  } catch {
    copied.textContent = "Select the command and copy it manually.";
  }
});

if (navigator.platform.startsWith("Win")) {
  const windows = document.querySelector(".windows");
  document.querySelector(".mac").classList.remove("primary");
  windows.classList.add("primary");
  windows.parentElement.prepend(windows);
}

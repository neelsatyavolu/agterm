try {
  const saved = localStorage.getItem("agterm-theme");
  if (saved === "light" || saved === "dark") document.documentElement.dataset.theme = saved;
} catch { /* Follow system appearance when storage is unavailable. */ }
if (!document.documentElement.dataset.theme && !CSS.supports("color", "light-dark(white, black)")) {
  document.documentElement.dataset.theme = matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
}

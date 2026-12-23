// Dark is the default. Light is a choice saved on this PC.
const KEY = "mylife.theme";

export type Theme = "dark" | "light";

export function getTheme(): Theme {
  return localStorage.getItem(KEY) === "light" ? "light" : "dark";
}

export function applyTheme(t: Theme = getTheme()) {
  document.documentElement.classList.toggle("light", t === "light");
}

export function setTheme(t: Theme) {
  localStorage.setItem(KEY, t);
  applyTheme(t);
}

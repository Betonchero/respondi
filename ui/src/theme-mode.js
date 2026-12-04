export const THEME_STORAGE_KEY = 'respondi.theme';

const GROUND = { light: '#e8e4da', dark: '#141513' };

export function systemTheme() {
  return window.matchMedia?.('(prefers-color-scheme: dark)').matches
    ? 'dark'
    : 'light';
}

export function storedTheme() {
  try {
    const value = localStorage.getItem(THEME_STORAGE_KEY);
    return value === 'light' || value === 'dark' ? value : null;
  } catch {
    return null;
  }
}

export function currentTheme() {
  return document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light';
}

export function applyTheme(theme) {
  const next = theme === 'dark' ? 'dark' : 'light';
  const root = document.documentElement;
  root.dataset.theme = next;
  root.style.colorScheme = next;
  document
    .querySelector('meta[name="theme-color"]')
    ?.setAttribute('content', GROUND[next]);
}

export function setTheme(theme) {
  applyTheme(theme);
  try {
    localStorage.setItem(THEME_STORAGE_KEY, currentTheme());
  } catch {
    // A blocked storage API only costs the preference, not the theme.
  }
}

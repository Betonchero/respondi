import { applyTheme, storedTheme, systemTheme } from './theme-mode.js';

applyTheme(storedTheme() ?? systemTheme());

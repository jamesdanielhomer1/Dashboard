# Lessons

What went wrong in this project, and what worked. Check a line against the code before you rely on it.

- Playwright's `page.keyboard` in a hidden browser typed on in the terminal although the field had lost its caret, so
  a real bug did not show. Test typing in a window (`headless: false` under `Xvfb`) with keys from `xdotool`.

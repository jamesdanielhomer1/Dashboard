// What needs attention now. The same list is behind the bell. No settings.

import { alertList } from "../../alerts.js";

export default {
  title: () => "Alerts",
  least: [250, 120, 300],
  metrics: () => [],

  create(body, _settings, page) {
    const { el, update } = alertList(page);
    body.append(el);
    return { update: () => void update() };
  },
};

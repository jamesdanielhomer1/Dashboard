// The small line drawings that only this page needs, on the same 24 by 24 grid as those of
// the dashboard.

const SVG = "http://www.w3.org/2000/svg";
const SIGNS = {
  mesh: ["M12 3l8 4.500v9L12 21l-8-4.500v-9z", "M12 12l8-4.500M12 12 4 7.500M12 12v9"],
  camera: ["M3 7h12v10H3z", "M15 11l6-3v8l-6-3"],
  light: ["M9 17h6M10 20.500h4", "M12 3a6 6 0 0 0-3.500 10.900V17h7v-3.100A6 6 0 0 0 12 3z"],
  sun: ["M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z", "M12 2.500v2M12 19.500v2M2.500 12h2M19.500 12h2M5.300 5.300l1.400 1.400M17.300 17.300l1.400 1.400M5.300 18.700l1.400-1.400M17.300 6.700l1.400-1.400"],
  empty: ["M12 4v16M4 12h16M7 7l10 10"],
  armature: ["M12 3l3 5-3 13-3-13z", "M9 8h6"],
  eye: ["M2.500 12S6 5.500 12 5.500 21.500 12 21.500 12 18 18.500 12 18.500 2.500 12 2.500 12z", "M12 9.500a2.500 2.500 0 1 0 0 5 2.500 2.500 0 0 0 0-5z"],
  closed: ["M3 10c2 3 5 5 9 5s7-2 9-5", "M12 15v3.500M6 13.500 4 16.500M18 13.500l2 3"],
};

export function sign(name) {
  const svg = document.createElementNS(SVG, "svg");
  for (const [key, value] of Object.entries({ viewBox: "0 0 24 24", "aria-hidden": "true", class: "icon" })) svg.setAttribute(key, value);
  for (const d of SIGNS[name] ?? SIGNS.mesh) {
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    svg.append(path);
  }
  return svg;
}

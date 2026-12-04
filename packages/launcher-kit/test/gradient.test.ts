import { afterEach, describe, expect, it } from "vitest";
import { applyAccentGradient, checkValues, gradientCss, gradientForeground, gradientProblems } from "../src";

const G = { angle: 90, stops: [{ color: "#ff3366", at: 0 }, { color: "#6633ff", at: 100 }] };

describe("gradientProblems", () => {
  it("accepts 2 to 4 stops in order, upper or lower case", () => {
    expect(gradientProblems(G, "/v")).toEqual([]);
    expect(
      gradientProblems({ angle: 0, stops: [{ color: "#AABBCC", at: 0 }, { color: "#000000", at: 50 }, { color: "#ffffff", at: 50 }, { color: "#123456", at: 100 }] }, "/v"),
    ).toEqual([]);
  });

  it("rejects a value that isn't {angle, stops}", () => {
    for (const v of ["#ff0000", null, [], { angle: 0 }, { ...G, extra: 1 }]) {
      expect(gradientProblems(v, "/v")).toEqual([{ path: "/v", message: "must be a gradient: {angle, stops}" }]);
    }
  });

  it("rejects an angle that isn't a whole number of degrees from 0 to 359", () => {
    for (const angle of [-1, 360, 45.5, "90", true]) {
      expect(gradientProblems({ ...G, angle }, "/v")).toEqual([
        { path: "/v/angle", message: "must be a whole number of degrees from 0 to 359" },
      ]);
    }
  });

  it("needs 2 to 4 stops", () => {
    for (const stops of [[], [G.stops[0]], [...G.stops, ...G.stops, G.stops[0]], "x"]) {
      expect(gradientProblems({ ...G, stops }, "/v")).toEqual([{ path: "/v/stops", message: "must have 2 to 4 stops" }]);
    }
  });

  it("checks each stop's shape, colour, position and order", () => {
    const at = (stops: unknown[]) => gradientProblems({ angle: 0, stops }, "/v");
    expect(at([{ color: "#000000", at: 0, x: 1 }, G.stops[1]])).toEqual([{ path: "/v/stops/0", message: "must be a stop: {color, at}" }]);
    expect(at([{ color: "red", at: 0 }, G.stops[1]])).toEqual([{ path: "/v/stops/0/color", message: "must be a #rrggbb colour" }]);
    expect(at([{ color: "#000000", at: 101 }, G.stops[1]])).toEqual([
      { path: "/v/stops/0/at", message: "must be a whole number from 0 to 100" },
    ]);
    expect(at([{ color: "#000000", at: 60 }, { color: "#ffffff", at: 40 }])).toEqual([
      { path: "/v/stops/1/at", message: "must not be before the previous stop" },
    ]);
  });
});

describe("checkValues with a gradient option", () => {
  const template = { options: [{ key: "accentGradient", type: "gradient", label: "Accent gradient" }] };
  it("is optional and checked when given", () => {
    expect(checkValues(template, {})).toEqual([]);
    expect(checkValues(template, { accentGradient: G })).toEqual([]);
    expect(checkValues(template, { accentGradient: { ...G, angle: 400 } })).toEqual([
      { path: "/values/accentGradient/angle", message: "must be a whole number of degrees from 0 to 359" },
    ]);
  });
});

describe("gradientCss", () => {
  it("writes a linear-gradient with the angle and the stops' positions", () => {
    expect(gradientCss(G)).toBe("linear-gradient(90deg, #ff3366 0%, #6633ff 100%)");
  });
});

describe("gradientForeground", () => {
  it("picks the text colour with the better worst-case contrast over every stop", () => {
    expect(gradientForeground({ angle: 0, stops: [{ color: "#ffe066", at: 0 }, { color: "#f2a91c", at: 100 }] })).toBe("#000000");
    expect(gradientForeground({ angle: 0, stops: [{ color: "#1a1a6e", at: 0 }, { color: "#6633ff", at: 100 }] })).toBe("#ffffff");
  });
});

describe("applyAccentGradient", () => {
  afterEach(() => applyAccentGradient(undefined));
  const style = () => document.documentElement.style;

  it("sets the fill and its text colour on <html>, and clearing falls back to the accent", () => {
    applyAccentGradient(G);
    expect(style().getPropertyValue("--accent-fill")).toBe("linear-gradient(90deg, #ff3366 0%, #6633ff 100%)");
    expect(style().getPropertyValue("--accent-fill-foreground")).toBe("#ffffff");
    applyAccentGradient(undefined);
    expect(style().getPropertyValue("--accent-fill")).toBe("");
    expect(style().getPropertyValue("--accent-fill-foreground")).toBe("");
  });

  it("ignores a bad value (falls back to the accent)", () => {
    applyAccentGradient({ angle: 0, stops: [] } as never);
    expect(style().getPropertyValue("--accent-fill")).toBe("");
  });
});

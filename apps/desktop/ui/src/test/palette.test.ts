import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const designDir = join(__dirname, "../../../../../design");
const srcDir = join(__dirname, "..");

const cssFiles = [join(designDir, "tokens.css"), join(srcDir, "styles.css")];

// The four allowed colors as RGB.
const PALETTE = { teal: [68, 187, 164], light: [231, 229, 223], gray: [211, 208, 203], graphite: [57, 62, 65] } as const;
const HEX = new Set(["#44bba4", "#e7e5df", "#d3d0cb", "#393e41"]);
const RGB = Object.values(PALETTE).map((c) => c.join(" "));

describe("CSS uses only the four palette colors", () => {
  for (const file of cssFiles) {
    const css = readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    it(file.split("/").slice(-2).join("/"), () => {
      for (const m of css.matchAll(/#[0-9a-fA-F]{3,8}\b/g)) expect(HEX.has(m[0].toLowerCase()), m[0]).toBe(true);
      for (const m of css.matchAll(/rgba?\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)/g)) {
        expect(RGB.includes(`${m[1]} ${m[2]} ${m[3]}`), m[0]).toBe(true);
      }
      expect(css).not.toMatch(/\b(hsla?|oklch|oklab|lab|lch|color-mix)\(/);
      expect(css).not.toMatch(/gradient\((?!var\()/); // only flat layers of palette variables
      expect(css).not.toMatch(/(?<![-\w])(red|green|blue|yellow|orange|purple|pink|black|white)\b\s*[;}]/);
    });
  }

  it("source files do not hardcode other colors", () => {
    const walk = (d: string): string[] =>
      readdirSync(d, { withFileTypes: true }).flatMap((e) =>
        e.isDirectory() ? (e.name === "bindings" || e.name === "test" ? [] : walk(join(d, e.name))) : [join(d, e.name)],
      );
    for (const f of walk(srcDir).filter((x) => /\.(tsx?|css)$/.test(x))) {
      for (const m of readFileSync(f, "utf8").matchAll(/#[0-9a-fA-F]{6}\b/g)) {
        expect(HEX.has(m[0].toLowerCase()), `${f}: ${m[0]}`).toBe(true);
      }
    }
  });
});

// WCAG relative luminance and contrast of text pairs, with alpha blended over the background.
const lin = (v: number) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const lum = ([r, g, b]: readonly number[]) => 0.2126 * lin(r!) + 0.7152 * lin(g!) + 0.0722 * lin(b!);
const mix = (fg: readonly number[], a: number, bg: readonly number[]) => fg.map((c, i) => c * a + bg[i]! * (1 - a));
const contrast = (a: readonly number[], b: readonly number[]) => {
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi! + 0.05) / (lo! + 0.05);
};

describe("text contrast meets WCAG AA (4.5:1)", () => {
  const { teal, light, gray, graphite } = PALETTE;
  const darkPanel = mix(light, 0.06, graphite);
  const darkRaised = mix(light, 0.1, graphite);
  const cases: [string, readonly number[], readonly number[]][] = [
    ["light: primary on app", graphite, light],
    ["light: primary on panel", graphite, gray],
    ["light: secondary (85%) on app", mix(graphite, 0.85, light), light],
    ["light: secondary (85%) on panel", mix(graphite, 0.85, gray), gray],
    ["on accent: graphite on teal", graphite, teal],
    ["dark: primary on app", light, graphite],
    ["dark: secondary on app", gray, graphite],
    ["dark: secondary on panel", gray, darkPanel],
    ["dark: primary on other bubble", light, darkRaised],
    ["dark: accent text on app", teal, graphite],
    ["selected row (teal 28%) in light", graphite, mix(teal, 0.28, light)],
    ["selected row (teal 24%) in dark", light, mix(teal, 0.24, graphite)],
  ];
  for (const [name, fg, bg] of cases) {
    it(name, () => expect(contrast(fg, bg)).toBeGreaterThanOrEqual(4.5));
  }
});

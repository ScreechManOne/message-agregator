import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const designDir = join(__dirname, "../../../../../design");
const srcDir = join(__dirname, "..");
const stripComments = (s: string) => s.replace(/\/\*[\s\S]*?\*\//g, "");
const css = (f: string) => stripComments(readFileSync(f, "utf8"));
const cssFiles = [join(designDir, "tokens.css"), join(srcDir, "styles.css")];

const walk = (d: string): string[] =>
  readdirSync(d, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? (e.name === "bindings" || e.name === "test" ? [] : walk(join(d, e.name))) : [join(d, e.name)],
  );
const sources = walk(srcDir).filter((f) => /\.(tsx?|css)$/.test(f));

describe("one corner radius everywhere", () => {
  it("tokens define a single radius plus a circle", () => {
    const tokens = css(join(designDir, "tokens.css"));
    expect([...tokens.matchAll(/--radius[\w-]*:/g)].map((m) => m[0])).toEqual(["--radius:", "--radius-full:"]);
  });

  for (const file of cssFiles.slice(1)) {
    it("styles.css: border-radius only from tokens (or 0)", () => {
      for (const m of css(file).matchAll(/border(?:-(?:top|bottom|start|end)-(?:left|right|start|end))?-radius\s*:\s*([^;}]+)/g)) {
        expect(m[1]!.trim(), m[0]).toMatch(/^(0|var\(--radius(-full)?\))$/);
      }
    });
  }

  it("components set no raw radius inline", () => {
    for (const f of sources.filter((x) => x.endsWith(".tsx"))) {
      expect(readFileSync(f, "utf8"), f).not.toMatch(/border-?[Rr]adius/);
    }
  });
});

describe("no decorative clichés", () => {
  for (const file of cssFiles) {
    const text = css(file);
    it(`${file.split("/").pop()}: no accent stripes, glows or gradients`, () => {
      // Colored stripe on one side of a card or panel.
      expect(text).not.toMatch(/border-(top|bottom|left|right)\s*:\s*[2-9]\d*px/);
      expect(text).not.toMatch(/border-(top|bottom|left|right)-width\s*:\s*[2-9]\d*px/);
      // Glow or offset drop shadow written inline (shadows come only from tokens).
      expect(text.replace(/--shadow-raised:[\s\S]*?;/, "")).not.toMatch(/box-shadow\s*:\s*-?\d+px\s+-?\d+px\s+\d+px/);
      // Only flat layers of one variable are allowed (a trick for opaque surfaces).
      const all = text.match(/linear-gradient\(/g) ?? [];
      const flat = text.match(/linear-gradient\(\s*(var\(--[\w-]+\))\s*,\s*\1\s*\)/g) ?? [];
      expect(flat.length).toBe(all.length);
    });
  }
});
